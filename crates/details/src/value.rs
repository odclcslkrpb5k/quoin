//! Values, and how each kind is written.

/// What a field says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Text(String),
    /// In bytes.
    Size(u64),
    /// Seconds since 1970.
    Time(i64),
    /// A user or a group, with its name if it has one.
    Account {
        name: Option<String>,
        id: u32,
    },
    /// Several, on one line.
    Several(Vec<Value>),
}

/// Units above bytes, each 1024 of the one before.
const UNITS: [&str; 6] = ["KiB", "MiB", "GiB", "TiB", "PiB", "EiB"];

/// A size as people read it: "1.5 MiB", "12 bytes".
#[must_use]
pub fn size_text(bytes: u64) -> String {
    if bytes < 1024 {
        return if bytes == 1 { "1 byte".to_owned() } else { format!("{bytes} bytes") };
    }
    // The largest unit that there is at least one of.
    let power = bytes.ilog2().checked_div(10).unwrap_or_default();
    let name = usize::try_from(power).ok().and_then(|power| UNITS.get(power.checked_sub(1)?));
    let one = 1_u128 << power.saturating_mul(10);
    // In tenths, to the nearest.
    let tenths = u128::from(bytes).saturating_mul(10).saturating_add(one >> 1) >> one.ilog2();
    let (whole, tenth) = (tenths.checked_div(10), tenths.checked_rem(10));
    format!("{}.{} {}", whole.unwrap_or_default(), tenth.unwrap_or_default(), name.unwrap_or(&"?"))
}

impl Value {
    /// As it is shown. `clock` writes a time, in seconds since 1970, where the user is.
    #[must_use]
    pub fn shown(&self, clock: &dyn Fn(i64) -> Option<String>) -> String {
        match self {
            Self::Text(text) => text.clone(),
            Self::Size(bytes) => format!("{} ({bytes} bytes)", size_text(*bytes)),
            Self::Time(seconds) => clock(*seconds).unwrap_or_else(|| "?".to_owned()),
            Self::Account { name: Some(name), id } => format!("{name} ({id})"),
            Self::Account { name: None, id } => id.to_string(),
            Self::Several(values) => {
                let all: Vec<String> = values.iter().map(|value| value.shown(clock)).collect();
                all.join(" · ")
            }
        }
    }
}
