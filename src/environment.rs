//! Host-neutral detection and migration data for Visual Studio / VS Code habits.
//! The host adapter deliberately stores a preset instead of pretending it can mutate
//! OpenIDEA's global keymap, because the current SDK exposes contributions but no keymap-write API.
use openidea_plugin::{
    Error, host,
    views::{Body, Button, Field, FieldValue, View, ViewEvent},
};
use serde::{Deserialize, Serialize};

pub const VIEW: &str = "environment";
const PRESET: &str = "csharp-toolkit.keymap-preset";

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct Detection {
    pub visual_studio: String,
    pub vs_code: String,
    pub notes: String,
}
impl Detection {
    pub fn summary(&self) -> String {
        format!(
            "Visual Studio: {}\nVS Code: {}\n{}",
            self.visual_studio, self.vs_code, self.notes
        )
    }
}

pub fn parse_version(output: &str) -> String {
    output
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("not found (empty output)")
        .chars()
        .take(120)
        .collect()
}
pub fn parse_vswhere(output: &str) -> String {
    output
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("not found (empty output)")
        .chars()
        .take(260)
        .collect()
}

pub fn detect() -> Detection {
    let vs_code = match host::run_process("code", &["--version".into()], None) {
        Ok(result) if result.status == Some(0) => parse_version(&result.stdout),
        _ => "not found or not approved".into(),
    };
    let visual_studio = match host::run_process(
        "vswhere.exe",
        &[
            "-latest".into(),
            "-products".into(),
            "*".into(),
            "-property".into(),
            "installationPath".into(),
        ],
        None,
    ) {
        Ok(result) if result.status == Some(0) => parse_vswhere(&result.stdout),
        _ => "not found or not approved".into(),
    };
    Detection { visual_studio, vs_code, notes: "Detection uses `vswhere.exe` and `code --version`; OpenIDEA must approve these optional process capabilities.".into() }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub enum Preset {
    #[default]
    Rider,
    VisualStudio,
    VsCode,
}
impl Preset {
    pub fn label(self) -> &'static str {
        match self {
            Self::Rider => "Rider",
            Self::VisualStudio => "Visual Studio",
            Self::VsCode => "VS Code",
        }
    }
    pub fn from_label(value: &str) -> Self {
        match value {
            "Visual Studio" => Self::VisualStudio,
            "VS Code" => Self::VsCode,
            _ => Self::Rider,
        }
    }
    pub fn commands(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Rider => &[
                ("navigate.structure", "Ctrl+F12"),
                ("navigate.usages", "Alt+F7"),
            ],
            Self::VisualStudio => &[
                ("navigate.symbol", "Ctrl+T"),
                ("navigate.usages", "Shift+F12"),
            ],
            Self::VsCode => &[
                ("navigate.structure", "Ctrl+Shift+O"),
                ("navigate.usages", "Shift+F12"),
            ],
        }
    }
}

#[derive(Default)]
pub struct Manager {
    pub detection: Option<Detection>,
    pub preset: Option<Preset>,
    pub feedback: String,
}
impl Manager {
    pub fn render(&mut self) -> Result<View, Error> {
        let preset = match self.preset {
            Some(preset) => preset,
            None => Preset::from_label(&host::storage::get(PRESET)?.unwrap_or_default()),
        };
        let detection = self
            .detection
            .as_ref()
            .map(Detection::summary)
            .unwrap_or_else(|| "Press Detect to inspect the local tools.".into());
        Ok(View::new(Body::Form(vec![
            Field::new("detection", "Installed tools", FieldValue::readonly_text(&detection, true)),
            Field::new("preset", "Keyboard preset", FieldValue::Choice(vec!["Rider".into(), "Visual Studio".into(), "VS Code".into()], preset.label().into())),
            Field::new("commands", "Suggested key bindings", FieldValue::readonly_text(&preset.commands().iter().map(|(command, key)| format!("{key}  {command}")).collect::<Vec<_>>().join("\n"), true)),
            Field::new("feedback", "Migration notes", FieldValue::readonly_text(if self.feedback.is_empty() { "Open Settings > Keymap to bind the shown commands. The SDK cannot rewrite the host keymap." } else { &self.feedback }, true)),
        ])).button(Button::new("detect", "Detect Visual Studio / VS Code").icon("refresh")).button(Button::new("apply", "Save preferred scheme")).button(Button::new("settings", "Open Keymap settings" )).status(".NET Developer Habits"))
    }
    pub fn handle(&mut self, event: ViewEvent) -> Result<(), Error> {
        match event {
            ViewEvent::Field(key, value) if key == "preset" => {
                self.preset = Some(Preset::from_label(&value))
            }
            ViewEvent::Button(id) if id == "detect" => self.detection = Some(detect()),
            ViewEvent::Button(id) if id == "apply" => {
                let preset = self.preset.unwrap_or(Preset::from_label(
                    &host::storage::get(PRESET)?.unwrap_or_default(),
                ));
                host::storage::set(PRESET, preset.label())?;
                self.feedback = format!(
                    "Saved the {} shortcut guide. Bind the listed commands in OpenIDEA Settings > Keymap; existing host shortcuts were not changed.",
                    preset.label()
                );
            }
            ViewEvent::Button(id) if id == "settings" => host::open_settings(Some("keymap"))?,
            _ => (),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_tool_output_without_shell_assumptions() {
        assert_eq!(parse_version("1.95.3\ncommit\n"), "1.95.3");
        assert_eq!(
            parse_vswhere("C:/Program Files/Microsoft Visual Studio/2022/Community"),
            "C:/Program Files/Microsoft Visual Studio/2022/Community"
        );
    }
    #[test]
    fn presets_are_explicit_about_host_keymap_limit() {
        assert_eq!(Preset::from_label("VS Code"), Preset::VsCode);
        assert_eq!(
            Preset::Rider.commands()[0],
            ("navigate.structure", "Ctrl+F12")
        );
    }
}
