//! Themes: a named set of UI colors plus the look of the cloud (glow, shimmer, dust, scan-lines).

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct ThemeDef {
    pub name: String,
    pub dark: bool,
    // colors, 0xRRGGBB
    pub bg: u32,
    pub panel: u32,
    pub card: u32,
    pub line: u32,
    pub text: u32,
    pub muted: u32,
    pub accent: u32,
    pub on_accent: u32,
    pub danger: u32,
    pub cloud_bg: u32,
    // look (0 = off, 1 = normal)
    /// Rim light and halo on cloud points.
    pub glow: f32,
    /// Strength of the tag shimmer.
    pub shimmer: f32,
    pub shimmer_speed: f32,
    /// Opacity of the cloud spheres.
    pub sphere: f32,
    /// Amount of drifting star dust in the cloud space.
    pub dust: f32,
    /// Glowing accent borders on panels and the cloud.
    pub neon: f32,
    /// Retro horizontal scan-lines over the cloud.
    pub scanlines: f32,
}

impl Default for ThemeDef {
    fn default() -> Self {
        ThemeDef::classic()
    }
}

impl ThemeDef {
    pub fn classic() -> ThemeDef {
        ThemeDef {
            name: "Classic".into(),
            dark: true,
            bg: 0x0d0f10,
            panel: 0x121516,
            card: 0x14181a,
            line: 0x2a3235,
            text: 0xece9e1,
            muted: 0x9ba4a8,
            accent: 0x0bda51,
            on_accent: 0x04170a,
            danger: 0xff8a7a,
            cloud_bg: 0x0f1213,
            glow: 0.0,
            shimmer: 1.0,
            shimmer_speed: 1.0,
            sphere: 1.0,
            dust: 1.0,
            neon: 0.0,
            scanlines: 0.0,
        }
    }

    pub fn classic_light() -> ThemeDef {
        ThemeDef {
            name: "Classic Light".into(),
            dark: false,
            bg: 0xf4f2ec,
            panel: 0xebe8e0,
            card: 0xffffff,
            line: 0xd2ccbf,
            text: 0x1d1f20,
            muted: 0x586266,
            accent: 0x08a63e,
            on_accent: 0xffffff,
            danger: 0xb3321f,
            cloud_bg: 0xfbfaf6,
            dust: 0.6,
            ..ThemeDef::classic()
        }
    }

    /// Same malachite green and warm text, pushed toward a neon retro look: deeper blue-black,
    /// glowing edges, rim-lit points, scan-lines.
    pub fn neon_retro() -> ThemeDef {
        ThemeDef {
            name: "Neon Retro".into(),
            dark: true,
            bg: 0x07090e,
            panel: 0x0b0f16,
            card: 0x0d121a,
            line: 0x1f3a33,
            text: 0xeef2ec,
            muted: 0x8fa9a6,
            accent: 0x0bda51,
            on_accent: 0x021208,
            danger: 0xff6f8f,
            cloud_bg: 0x05070b,
            glow: 1.0,
            shimmer: 1.3,
            shimmer_speed: 1.25,
            sphere: 1.5,
            dust: 1.4,
            neon: 0.8,
            scanlines: 0.6,
        }
    }

    pub fn builtins() -> Vec<ThemeDef> {
        vec![ThemeDef::classic(), ThemeDef::classic_light(), ThemeDef::neon_retro()]
    }

    pub fn is_builtin_name(name: &str) -> bool {
        ThemeDef::builtins().iter().any(|t| t.name == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn themes_round_trip_and_missing_fields_fall_back() {
        let t = ThemeDef::neon_retro();
        let back: ThemeDef = serde_json::from_str(&serde_json::to_string(&t).unwrap()).unwrap();
        assert_eq!(t, back);
        let partial: ThemeDef = serde_json::from_str(r#"{"name":"X","accent":255}"#).unwrap();
        assert_eq!(partial.accent, 255);
        assert_eq!(partial.bg, ThemeDef::classic().bg);
        assert!(ThemeDef::is_builtin_name("Neon Retro") && !ThemeDef::is_builtin_name("X"));
    }
}
