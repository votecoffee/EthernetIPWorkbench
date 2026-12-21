use crate::{
    explicit::{self, ReadPath},
    model::{CaptureField, Kind, Selection, Settings, Value},
    scanner::{IdentityPin, RollingInput},
};
use serde::{Deserialize, Serialize};

/// Operator controls are data. The profile never carries permission to connect or write.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Panel {
    pub title: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub readbacks: Vec<Readback>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signal_stats: Option<SignalWindow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stability_field: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<Action>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings_read: Option<SettingsRead>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_seed: Option<OutputSeed>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quick_connect: Option<IdentityPin>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub editors: Vec<Editor>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Readback {
    pub label: String,
    pub field: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decimal_places: Option<u8>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub unit: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignalWindow {
    pub field: String,
    pub window_ms: u32,
}

impl Readback {
    pub fn format(&self, value: Value<&[u8]>) -> String {
        let text = match (self.decimal_places, value) {
            (Some(places), Value::Signed(count)) => {
                let number = fixed_decimal(count.unsigned_abs(), places);
                if count < 0 {
                    format!("-{number}")
                } else {
                    number
                }
            }
            (Some(places), Value::Unsigned(count)) => fixed_decimal(count, places),
            (_, value) => value.to_string(),
        };
        self.with_unit(text)
    }

    pub fn format_statistic(&self, value: f64) -> String {
        let text = if let Some(places) = self.decimal_places {
            let units = value / 10_f64.powi(places.into());
            format!("{units:.digits$}", digits = usize::from(places))
        } else {
            format!("{value:.3}")
        };
        self.with_unit(text)
    }

    fn with_unit(&self, value: String) -> String {
        if self.unit.is_empty() {
            value
        } else {
            format!("{value} {}", self.unit)
        }
    }
}

fn fixed_decimal(count: u64, places: u8) -> String {
    if places == 0 {
        return count.to_string();
    }
    let scale = 10_u64.pow(places.into());
    format!(
        "{}.{:0width$}",
        count / scale,
        count % scale,
        width = places.into()
    )
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Action {
    pub label: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub direct: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<Command>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unavailable: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Command {
    pub output: String,
    pub value: String,
    pub idle: String,
    pub hold_ms: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub require_stable: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettingsRead {
    pub path: ReadPath,
    pub reply_bytes: usize,
    pub fields: Vec<CaptureField>,
}

impl SettingsRead {
    pub fn read(&self, cfg: &Settings, expected: IdentityPin) -> Result<Vec<u8>, String> {
        let bytes = explicit::read_verified_attribute(cfg, expected, self.path)?;
        if bytes.len() != self.reply_bytes {
            return Err(format!(
                "Settings reply has {} bytes, expected {}",
                bytes.len(),
                self.reply_bytes
            ));
        }
        Ok(bytes)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Editor {
    pub label: String,
    pub output: String,
    pub min: i64,
    pub max: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub readback: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub apply_command: Option<Command>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<Choice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires: Option<Condition>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    pub value: i64,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Condition {
    pub readback: String,
    pub equals: i64,
    pub message: String,
}

/// Build the initial owner payload from a verified explicit settings snapshot.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutputSeed {
    pub copies: Vec<CopyRange>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub require_zero: Vec<ReadRange>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CopyRange {
    pub input_offset: usize,
    pub output_offset: usize,
    pub bytes: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadRange {
    pub offset: usize,
    pub bytes: usize,
}

fn region(offset: usize, count: usize, size: usize) -> Result<std::ops::Range<usize>, String> {
    if count == 0 || offset.checked_add(count).is_none_or(|end| end > size) {
        return Err("Operator output seed range exceeds its assembly".into());
    }
    Ok(offset..offset + count)
}

impl OutputSeed {
    pub fn build(&self, snapshot: &[u8], output_size: usize) -> Result<Vec<u8>, String> {
        for rule in &self.require_zero {
            let range = region(rule.offset, rule.bytes, snapshot.len())?;
            if snapshot[range].iter().any(|&byte| byte != 0) {
                return Err(format!(
                    "Cannot mirror settings. Readback at byte {} must be zero for this output size.",
                    rule.offset
                ));
            }
        }
        let mut data = vec![0; output_size];
        let mut used = vec![false; output_size];
        if self.copies.is_empty() {
            return Err("The operator output seed requires at least one copy range".into());
        }
        for copy in &self.copies {
            let src = region(copy.input_offset, copy.bytes, snapshot.len())?;
            let dst = region(copy.output_offset, copy.bytes, output_size)?;
            if used[dst.clone()].iter().any(|&used| used) {
                return Err("Operator output seed overlaps itself".into());
            }
            used[dst.clone()].fill(true);
            data[dst].copy_from_slice(&snapshot[src]);
        }
        Ok(data)
    }
}

pub fn field(fields: &[CaptureField], name: &str) -> Result<Selection, String> {
    fields
        .iter()
        .find(|entry| entry.name == name)
        .map(|entry| entry.selection)
        .ok_or_else(|| format!("Unknown operator field {name:?}"))
}

impl Command {
    pub fn encode(&self, cfg: &Settings, base: &[u8]) -> Result<Vec<u8>, String> {
        let selection = field(&cfg.output_fields, &self.output)?;
        let mut idle = base.to_vec();
        selection.encode(&self.idle, &mut idle)?;
        if idle != base {
            return Err(format!(
                "Output {:?} must be idle before sending a command",
                self.output
            ));
        }
        let mut data = idle;
        selection.encode(&self.value, &mut data)?;
        if data == base {
            return Err("The command value equals idle".into());
        }
        Ok(data)
    }
}

impl Editor {
    pub fn encode(&self, cfg: &Settings, base: &[u8], input: &str) -> Result<Vec<u8>, String> {
        let value: i64 = input
            .trim()
            .parse()
            .map_err(|_| format!("Enter an integer for {}", self.label))?;
        if !(self.min..=self.max).contains(&value) {
            return Err(format!(
                "{} must be between {} and {}",
                self.label, self.min, self.max
            ));
        }
        if !self.choices.is_empty() && !self.choices.iter().any(|choice| choice.value == value) {
            return Err(format!("Select a listed value for {}", self.label));
        }
        let mut data = base.to_vec();
        field(&cfg.output_fields, &self.output)?.encode(&value.to_string(), &mut data)?;
        Ok(data)
    }
}

impl Panel {
    pub fn stats_readback(&self) -> Option<&Readback> {
        let field = &self.signal_stats.as_ref()?.field;
        self.readbacks
            .iter()
            .find(|readback| &readback.field == field)
    }

    pub fn rolling_input(&self, cfg: &Settings) -> Result<Option<RollingInput>, String> {
        let Some(signal) = &self.signal_stats else {
            return Ok(None);
        };
        if self.stats_readback().is_none() {
            return Err(format!(
                "Signal field {:?} must reference a displayed readback",
                signal.field
            ));
        }
        let input = RollingInput {
            selection: field(&cfg.capture_fields, &signal.field)?,
            window_ms: signal.window_ms,
        };
        input.validate(cfg)?;
        Ok(Some(input))
    }

    pub fn validate(&self, cfg: &Settings) -> Result<(), String> {
        if self.title.trim().is_empty() {
            return Err("Enter an operator panel title".into());
        }
        for readback in &self.readbacks {
            let selection = field(&cfg.capture_fields, &readback.field)?;
            if readback.decimal_places.is_some_and(|places| places > 9)
                || (readback.decimal_places.is_some() && !integer(selection))
            {
                return Err(format!(
                    "{} needs an integer field and 0â€“9 decimal places",
                    readback.label
                ));
            }
        }
        self.rolling_input(cfg)?;
        if let Some(name) = &self.stability_field
            && field(&cfg.capture_fields, name)?.kind != Kind::Bool
        {
            return Err("The operator stability field must be Boolean".into());
        }
        if let Some(snapshot) = &self.settings_read {
            snapshot.path.validate()?;
            if snapshot.path.attribute.is_none() || !(1..=4096).contains(&snapshot.reply_bytes) {
                return Err("Settings read requires an attribute and 1â€“4096 reply bytes".into());
            }
            let mut names = std::collections::HashSet::new();
            for entry in &snapshot.fields {
                if entry.name.trim().is_empty() || !names.insert(&entry.name) {
                    return Err("Settings read fields require distinct nonempty names".into());
                }
                entry.selection.validate(snapshot.reply_bytes)?;
            }
        }
        if self.quick_connect.is_some()
            && (self.output_seed.is_none() || cfg.config_size != 0)
        {
            return Err(
                "One-click owner connection requires an output seed and no configuration bytes"
                    .into(),
            );
        }
        if let Some(seed) = &self.output_seed {
            let read = self
                .settings_read
                .as_ref()
                .ok_or("An output seed requires a settings read")?;
            if cfg.input_only || cfg.output_min_size.is_some() || cfg.output_size == 0 {
                return Err("An output seed requires fixed-size Exclusive Owner output".into());
            }
            seed.build(&vec![0; read.reply_bytes], usize::from(cfg.output_size))?;
        }
        for action in &self.actions {
            match (&action.command, &action.unavailable) {
                (Some(cmd), None) => {
                    if !(20..=2000).contains(&cmd.hold_ms)
                        || (cmd.require_stable && self.stability_field.is_none())
                    {
                        return Err(format!(
                            "{} needs a 20â€“2000 ms hold and a stability field if required",
                            action.label
                        ));
                    }
                    if cfg.input_only {
                        return Err("Operator commands require an Exclusive Owner profile".into());
                    }
                    cmd.encode(cfg, &cfg.output()?)?;
                }
                (None, Some(reason)) if !reason.trim().is_empty() => {}
                _ => {
                    return Err(format!(
                        "{} needs either a command or an unavailable reason",
                        action.label
                    ));
                }
            }
        }
        for editor in &self.editors {
            let selection = field(&cfg.output_fields, &editor.output)?;
            if cfg.input_only || !integer(selection) || editor.min > editor.max {
                return Err(format!(
                    "{} needs a writable integer field and a valid range",
                    editor.label
                ));
            }
            let base = cfg.output()?;
            let values = if editor.choices.is_empty() {
                vec![editor.min, editor.max]
            } else {
                editor.choices.iter().map(|choice| choice.value).collect()
            };
            for value in values {
                let updated = editor.encode(cfg, &base, &value.to_string())?;
                if let Some(command) = &editor.apply_command {
                    command.encode(cfg, &updated)?;
                }
            }
            if let Some(readback) = &editor.readback {
                let snapshot = self
                    .settings_read
                    .as_ref()
                    .ok_or("Editor readbacks need a settings read")?;
                field(&snapshot.fields, readback)?;
            }
            if let Some(command) = &editor.apply_command {
                if !(20..=2000).contains(&command.hold_ms)
                    || (command.require_stable && self.stability_field.is_none())
                {
                    return Err(format!(
                        "{} needs a 20–2000 ms apply hold and a stability field if required",
                        editor.label
                    ));
                }
            }
            if let Some(condition) = &editor.requires {
                let snapshot = self
                    .settings_read
                    .as_ref()
                    .ok_or("Editor conditions need a settings read")?;
                field(&snapshot.fields, &condition.readback)?;
            }
        }
        Ok(())
    }
}

fn integer(selection: Selection) -> bool {
    selection.bit.is_none()
        && matches!(
            selection.kind,
            Kind::I8
                | Kind::U8
                | Kind::I16
                | Kind::U16
                | Kind::I32
                | Kind::U32
                | Kind::I64
                | Kind::U64
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_seed_requires_full_readback_and_preserves_bytes() {
        let seed = OutputSeed {
            copies: vec![CopyRange {
                input_offset: 2,
                output_offset: 1,
                bytes: 3,
            }],
            require_zero: vec![ReadRange {
                offset: 5,
                bytes: 1,
            }],
        };
        let read = [0xff, 0xff, 1, 2, 3, 0];
        assert_eq!(seed.build(&read, 4).unwrap(), [0, 1, 2, 3]);
        assert!(seed.build(&read[..5], 4).is_err());
        assert!(seed.build(&read, 3).is_err());
        assert!(seed.build(&[0xff, 0xff, 1, 2, 3, 7], 4).is_err());
    }

    #[test]
    fn signed_operator_readbacks_use_exact_decimal_places() {
        let readback = Readback {
            label: "Gross".into(),
            field: "gross".into(),
            decimal_places: Some(4),
            unit: "kg".into(),
        };
        assert_eq!(readback.format(Value::Signed(6036)), "0.6036 kg");
        assert_eq!(readback.format(Value::Signed(-7)), "-0.0007 kg");
        assert_eq!(readback.format_statistic(6036.75), "0.6037 kg");
        assert_eq!(readback.format_statistic(9.0), "0.0009 kg");
        assert_eq!(
            readback.format(Value::Signed(i64::MIN)),
            "-922337203685477.5808 kg"
        );
    }
}
