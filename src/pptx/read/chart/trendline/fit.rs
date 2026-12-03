//! Regression in scaled coordinates; normal equations would square the
//! condition number, particularly for sixth-order or date-sized x values.
use anyhow::{Result, ensure};

pub(super) struct Fit {
    kind: Kind,
    polynomial: Polynomial,
    pub r_squared: Option<f64>,
}

#[derive(Clone, Copy)]
enum Kind {
    Polynomial,
    Exponential,
    Logarithmic,
    Power,
}

struct Polynomial {
    center: f64,
    scale: f64,
    coefficients: Vec<f64>,
}

impl Fit {
    pub fn new(
        kind: &str,
        points: &[[f64; 2]],
        order: usize,
        intercept: Option<f64>,
    ) -> Result<Self> {
        let kind = match kind {
            "linear" | "poly" => Kind::Polynomial,
            "exp" => Kind::Exponential,
            "log" => Kind::Logarithmic,
            "power" => Kind::Power,
            _ => anyhow::bail!("unknown regression type"),
        };
        let log_x = matches!(kind, Kind::Logarithmic | Kind::Power);
        let log_y = matches!(kind, Kind::Exponential | Kind::Power);
        ensure!(points.len() >= 2, "regression needs at least two points");
        ensure!(
            points
                .iter()
                .all(|p| (!log_x || p[0] > 0.) && (!log_y || p[1] > 0.)),
            "logarithmic regression requires positive values"
        );
        let data: Vec<_> = points
            .iter()
            .map(|&[x, y]| {
                [
                    if log_x { x.ln() } else { x },
                    if log_y { y.ln() } else { y },
                ]
            })
            .collect();
        let fixed = match kind {
            Kind::Polynomial => intercept,
            Kind::Exponential => {
                ensure!(
                    intercept.is_none_or(|v| v > 0.),
                    "exponential intercept must be positive"
                );
                intercept.map(f64::ln)
            }
            // Office only offers a fixed intercept for linear, polynomial and exponential fits.
            _ => None,
        };
        let polynomial = Polynomial::fit(&data, order, fixed)?;
        let mut fit = Self {
            kind,
            polynomial,
            r_squared: None,
        };
        let predicted: Vec<_> = points
            .iter()
            .map(|p| fit.evaluate(p[0]))
            .collect::<Option<_>>()
            .ok_or_else(|| anyhow::anyhow!("non-finite regression result"))?;
        // Office displays correlation squared in the original y coordinates,
        // including exponential/power and nonzero fixed-intercept fits. A zero
        // polynomial intercept instead uses the uncentered sum of squares.
        fit.r_squared = score(
            points,
            &predicted,
            matches!(kind, Kind::Polynomial) && intercept == Some(0.),
        );
        Ok(fit)
    }

    pub fn evaluate(&self, x: f64) -> Option<f64> {
        if matches!(self.kind, Kind::Logarithmic | Kind::Power) && x <= 0. {
            return None;
        }
        let x = if matches!(self.kind, Kind::Logarithmic | Kind::Power) {
            x.ln()
        } else {
            x
        };
        let y = self.polynomial.evaluate(x);
        let y = if matches!(self.kind, Kind::Exponential | Kind::Power) {
            y.exp()
        } else {
            y
        };
        y.is_finite().then_some(y)
    }

    // (text, superscript). Keep equations editable without rasterizing or
    // depending on a math font merely to raise an exponent.
    pub fn equation(&self, number: impl Fn(f64) -> String) -> Option<Vec<(String, bool)>> {
        let c = self.polynomial.expanded();
        if !c.iter().all(|c| c.is_finite()) {
            return None;
        }
        let mut out = vec![("y = ".into(), false)];
        match self.kind {
            Kind::Exponential | Kind::Power => {
                let a = c[0].exp();
                if !a.is_finite() || a == 0. {
                    // Date serials can make the unshifted coefficient underflow
                    // even when every plotted prediction is finite. Keep the
                    // equivalent centered equation rather than displaying 0e^x.
                    let center = self.polynomial.center;
                    let y = self.polynomial.evaluate(center).exp();
                    let exp = matches!(self.kind, Kind::Exponential);
                    let x = if exp { center } else { center.exp() };
                    if !y.is_finite() || y == 0. || !x.is_finite() {
                        return None;
                    }
                    out.push((
                        if exp {
                            format!("{}e", number(y))
                        } else {
                            format!("{}(x / {})", number(y), number(x))
                        },
                        false,
                    ));
                    out.push((
                        if exp {
                            format!(
                                "{}(x {} {})",
                                number(c[1]),
                                if x < 0. { "+" } else { "-" },
                                number(x.abs())
                            )
                        } else {
                            number(c[1])
                        },
                        true,
                    ));
                    return Some(out);
                }
                let exp = matches!(self.kind, Kind::Exponential);
                out.push((
                    format!("{}{}", number(a), if exp { "e" } else { "x" }),
                    false,
                ));
                out.push((
                    format!("{}{}", number(c[1]), if exp { "x" } else { "" }),
                    true,
                ));
            }
            Kind::Logarithmic => {
                out.push((format!("{}ln(x)", number(c[1])), false));
                out.push((
                    format!(
                        " {} {}",
                        if c[0] < 0. { "-" } else { "+" },
                        number(c[0].abs())
                    ),
                    false,
                ));
            }
            Kind::Polynomial => {
                let tolerance = self
                    .polynomial
                    .coefficients
                    .iter()
                    .fold(0.0_f64, |m, c| m.max(c.abs()))
                    * 1e-12;
                let x_scale = (self.polynomial.center.abs() + self.polynomial.scale).max(1.);
                let mut first = true;
                for (power, &value) in c.iter().enumerate().rev() {
                    let threshold = tolerance / x_scale.powi(power as i32);
                    if value.abs() <= threshold && (power != 0 || !first) {
                        continue;
                    }
                    let sign = if first {
                        if value < 0. { "-" } else { "" }
                    } else if value < 0. {
                        " - "
                    } else {
                        " + "
                    };
                    out.push((
                        format!(
                            "{sign}{}{}",
                            number(value.abs()),
                            if power > 0 { "x" } else { "" }
                        ),
                        false,
                    ));
                    if power > 1 {
                        out.push((power.to_string(), true));
                    }
                    first = false;
                }
            }
        }
        Some(out)
    }
}

impl Polynomial {
    fn evaluate(&self, x: f64) -> f64 {
        let z = (x - self.center) / self.scale;
        self.coefficients.iter().rev().fold(0., |v, c| v * z + c)
    }

    fn expanded(&self) -> Vec<f64> {
        let mut result = vec![0.];
        for &coefficient in self.coefficients.iter().rev() {
            let mut next = vec![0.; result.len() + 1];
            for (i, &v) in result.iter().enumerate() {
                next[i] -= v * (self.center / self.scale);
                next[i + 1] += v / self.scale;
            }
            next[0] += coefficient;
            result = next;
        }
        result.pop();
        result
    }

    fn fit(points: &[[f64; 2]], degree: usize, fixed: Option<f64>) -> Result<Self> {
        let low = points.iter().map(|p| p[0]).fold(f64::INFINITY, f64::min);
        let high = points
            .iter()
            .map(|p| p[0])
            .fold(f64::NEG_INFINITY, f64::max);
        let center = if fixed.is_some() {
            0.
        } else {
            low / 2. + high / 2.
        };
        let scale = points
            .iter()
            .map(|p| (p[0] - center).abs())
            .fold(0.0_f64, f64::max);
        ensure!(
            high > low && scale.is_finite() && scale > 0.,
            "regression has no distinct x values"
        );
        let first = usize::from(fixed.is_some());
        let count = degree + 1 - first;
        ensure!(
            points.len() >= count,
            "not enough points for polynomial order {degree}"
        );
        let fixed = fixed.unwrap_or(0.);
        let y_scale = points
            .iter()
            .map(|p| (p[1] - fixed).abs())
            .fold(1.0_f64, f64::max);
        ensure!(
            y_scale.is_finite(),
            "regression values exceed numeric range"
        );
        let y: Vec<_> = points.iter().map(|p| (p[1] - fixed) / y_scale).collect();
        let mut q: Vec<Vec<f64>> = Vec::new();
        let mut r = vec![vec![0.; count]; count];
        for (j, power) in (first..=degree).enumerate() {
            let mut column: Vec<_> = points
                .iter()
                .map(|p| ((p[0] - center) / scale).powi(power as i32))
                .collect();
            let original = dot(&column, &column).sqrt();
            // Reorthogonalization prevents high powers of x from reintroducing
            // components in the previously eliminated columns.
            for _ in 0..2 {
                for (i, basis) in q.iter().enumerate() {
                    let amount = dot(basis, &column);
                    r[i][j] += amount;
                    for (v, b) in column.iter_mut().zip(basis) {
                        *v -= amount * b;
                    }
                }
            }
            let norm = dot(&column, &column).sqrt();
            ensure!(
                norm.is_finite() && norm > original * 1e-11 && norm > 0.,
                "singular polynomial regression"
            );
            r[j][j] = norm;
            column.iter_mut().for_each(|v| *v /= norm);
            q.push(column);
        }
        let mut solution: Vec<_> = q.iter().map(|basis| dot(basis, &y)).collect();
        for i in (0..count).rev() {
            for j in i + 1..count {
                solution[i] -= r[i][j] * solution[j];
            }
            solution[i] /= r[i][i];
        }
        solution.iter_mut().for_each(|v| *v *= y_scale);
        if first == 1 {
            solution.insert(0, fixed);
        }
        ensure!(
            solution.iter().all(|v| v.is_finite()),
            "non-finite polynomial coefficients"
        );
        Ok(Self {
            center,
            scale,
            coefficients: solution,
        })
    }
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

fn score(points: &[[f64; 2]], predicted: &[f64], uncentered: bool) -> Option<f64> {
    let scale = points
        .iter()
        .map(|p| p[1].abs())
        .chain(predicted.iter().map(|v| v.abs()))
        .fold(0.0_f64, f64::max);
    if scale == 0. {
        return None;
    }
    let observed: Vec<_> = points.iter().map(|p| p[1] / scale).collect();
    let predicted: Vec<_> = predicted.iter().map(|v| v / scale).collect();
    let score = if uncentered {
        let error: f64 = observed
            .iter()
            .zip(&predicted)
            .map(|(y, p)| (y - p).powi(2))
            .sum();
        1. - error / dot(&observed, &observed)
    } else {
        let n = observed.len() as f64;
        let ym = observed.iter().sum::<f64>() / n;
        let pm = predicted.iter().sum::<f64>() / n;
        let dy: Vec<_> = observed.iter().map(|y| y - ym).collect();
        let dp: Vec<_> = predicted.iter().map(|p| p - pm).collect();
        dot(&dy, &dp).powi(2) / (dot(&dy, &dy) * dot(&dp, &dp))
    };
    score.is_finite().then(|| score.clamp(0., 1.))
}
