use crate::{Error, Field, Kind, Params, Rule, Signature, Value};

#[derive(Clone, Default)]
pub(crate) struct Length(Option<Measure>);

// Explicit units bind to text, even before a dynamic input has a concrete
// kind. Keep only the immutable bounds on the plan, never the input.
#[derive(Clone)]
struct Measure {
    unit: Unit,
    min: usize,
    max: usize,
}

#[derive(Clone, Copy)]
enum Unit {
    Chars,
    Bytes,
    #[cfg(feature = "graphemes")]
    Graphemes,
}

fn invalid(reason: impl Into<String>) -> Error {
    Error::InvalidRuleExpression {
        expression: "length".to_owned(),
        reason: reason.into(),
    }
}

fn shape(params: &Params) -> Result<(), Error> {
    let exact = params.text("exact").is_some();
    let min = params.text("min").is_some();
    let max = params.text("max").is_some();
    if !exact && !min && !max {
        return Err(invalid("length requires 'exact', 'min', or 'max'"));
    }
    if exact && (min || max) {
        return Err(invalid(
            "length 'exact' cannot be combined with 'min' or 'max'",
        ));
    }
    Ok(())
}

impl Length {
    pub(in crate::rules) fn bind(params: &Params) -> Result<Self, Error> {
        let Some(unit) = params.text("unit") else {
            return Ok(Self::default());
        };
        let unit = match unit {
            "chars" => Unit::Chars,
            "bytes" => Unit::Bytes,
            #[cfg(feature = "graphemes")]
            "graphemes" => Unit::Graphemes,
            #[cfg(not(feature = "graphemes"))]
            "graphemes" => {
                return Err(invalid("unit 'graphemes' requires the 'graphemes' feature"));
            }
            other => return Err(invalid(format!("unknown length unit '{other}'"))),
        };
        shape(params)?;
        let bound = |name: &str, text: &str| {
            text.parse::<i128>()
                .ok()
                .filter(|&n| n >= 0)
                .ok_or_else(|| {
                    invalid(format!("parameter '{name}' must be a non-negative integer"))
                })
        };
        let (min, max) = if let Some(text) = params.text("exact") {
            let n = bound("exact", text)?;
            (n, n)
        } else {
            let min = params
                .text("min")
                .map(|s| bound("min", s))
                .transpose()?
                .unwrap_or(0);
            let max = params
                .text("max")
                .map(|s| bound("max", s))
                .transpose()?
                .unwrap_or(i128::MAX);
            if min > max {
                return Err(invalid(format!(
                    "minimum '{min}' must not be greater than maximum '{max}'"
                )));
            }
            (min, max)
        };
        // Compare before narrowing. No Rust str can have usize::MAX bytes.
        Ok(Self(Some(Measure {
            unit,
            min: usize::try_from(min).unwrap_or(usize::MAX),
            max: usize::try_from(max).unwrap_or(usize::MAX),
        })))
    }
}

impl Measure {
    fn accepts(&self, text: &str) -> bool {
        match self.unit {
            Unit::Chars => text.__length_in(self.min as i128, self.max as i128),
            Unit::Bytes => (self.min..=self.max).contains(&text.len()),
            #[cfg(feature = "graphemes")]
            Unit::Graphemes => {
                use unicode_segmentation::UnicodeSegmentation;
                if self.min > text.len() {
                    return false;
                }
                let mut clusters = text.graphemes(true);
                // Every cluster consumes at least one byte. Stop at the lower
                // bound if the upper bound is guaranteed, else at max + 1.
                if self.max >= text.len() {
                    return self.min == 0 || clusters.nth(self.min - 1).is_some();
                }
                let count = clusters.take(self.max + 1).count();
                (self.min..=self.max).contains(&count)
            }
        }
    }
}

impl Rule for Length {
    fn signature(&self) -> Signature {
        Signature::named(&["min", "max", "exact", "unit"], &[])
    }

    fn validate_params(&self, field: &Field<'_>) -> Result<(), Error> {
        if self.0.is_some() {
            return match field.value().kind() {
                Kind::String | Kind::Option => Ok(()),
                _ => Err(invalid("a length unit requires a string")),
            };
        }
        shape(field.params())?;
        for name in ["min", "max", "exact"] {
            if field.params().text(name).is_some() {
                super::validate(field, name)?;
            }
        }
        if field.params().text("min").is_some() && field.params().text("max").is_some() {
            super::validate_bounds(field, "length")?;
        }
        Ok(())
    }

    async fn check(&self, field: &Field<'_>) -> Result<bool, Error> {
        if let Some(measure) = &self.0 {
            let text = field
                .value()
                .string()
                .ok_or_else(|| invalid("a length unit requires a string value"))?;
            return Ok(measure.accepts(&text));
        }
        if field.params().text("exact").is_some() {
            return super::satisfies(field, "exact", super::Relation::Eq);
        }

        match (field.params().text("min"), field.params().text("max")) {
            (Some(_), Some(_)) => super::within(field),
            (Some(_), None) => super::satisfies(field, "min", super::Relation::Gte),
            (None, Some(_)) => super::satisfies(field, "max", super::Relation::Lte),
            (None, None) => Ok(false),
        }
    }
}
