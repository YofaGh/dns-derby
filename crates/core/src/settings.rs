//! The look, shared by the TUI and GUI, and whether the window looks for updates.

use std::path::{Path, PathBuf};
use std::{fs, io};

use dns_derby_platform::APP_NAME;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    #[default]
    Auto,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Accent {
    #[default]
    Sunset,
    Rose,
    Violet,
    Ocean,
    Forest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: Theme,
    pub accent: Accent,
    pub check_updates: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { theme: Theme::default(), accent: Accent::default(), check_updates: true }
    }
}

impl Settings {
    /// The defaults if there are none yet or the file is damaged: only the look is lost.
    pub fn load() -> Self {
        path().map(|p| Self::load_from(&p)).unwrap_or_default()
    }

    pub fn save(self) -> io::Result<()> {
        self.save_to(&path().ok_or(io::ErrorKind::NotFound)?)
    }

    fn load_from(path: &Path) -> Self {
        fs::read(path).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
    }

    fn save_to(self, path: &Path) -> io::Result<()> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        fs::write(path, serde_json::to_vec_pretty(&self)?)
    }
}

fn path() -> Option<PathBuf> {
    Some(directories::BaseDirs::new()?.config_dir().join(APP_NAME).join("settings.json"))
}

/// Colours as 0xAARRGGBB.
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub bg: u32,
    pub raised: u32,
    pub field: u32,
    pub ink: u32,
    pub ink2: u32,
    pub ink3: u32,
    pub hover: u32,
    pub press: u32,
    pub accent: u32,
    pub on_accent: u32,
    pub button: u32,
    pub on_button: u32,
    pub sub: u32,
    /// Header gradient: top, 64% and bottom.
    pub sky: [u32; 3],
    pub ok: u32,
    pub warn: u32,
    pub bad: u32,
}

#[rustfmt::skip]
pub fn palette(accent: Accent, dark: bool) -> Palette {
    match (accent, dark) {
        (Accent::Sunset, false) => Palette { bg: 0xffff_ffff, raised: 0xffff_f1ec, field: 0xb3ff_ffff, ink: 0xff2b_1020, ink2: 0xff66_475a, ink3: 0xff78_5a69, hover: 0x122b_1020, press: 0x222b_1020, accent: 0xffc2_322c, on_accent: 0xffff_ffff, button: 0xff2b_1020, on_button: 0xffff_ffff, sub: 0xff5a_2f40, sky: [0xffff_e9de, 0xffff_c9b4, 0xffff_9f86], ok: 0xff23_733a, warn: 0xff8f_5f00, bad: 0xffb3_261e },
        (Accent::Sunset, true) => Palette { bg: 0xff1d_1019, raised: 0xff2c_1825, field: 0x1cff_ffff, ink: 0xfffd_eeea, ink2: 0xffd3_b8c0, ink3: 0xffab_8f9a, hover: 0x16ff_eae4, press: 0x28ff_eae4, accent: 0xffff_8f70, on_accent: 0xff2b_1020, button: 0xffff_dccd, on_button: 0xff2b_1020, sub: 0xfff6_d5d2, sky: [0xff30_112b, 0xff76_243f, 0xffdd_5b41], ok: 0xff7f_d39a, warn: 0xfff0_bd5a, bad: 0xffff_9d92 },
        (Accent::Rose, false) => Palette { bg: 0xffff_ffff, raised: 0xffff_f0f2, field: 0xb3ff_ffff, ink: 0xff23_132b, ink2: 0xff5b_4a67, ink3: 0xff6e_5d76, hover: 0x1223_132b, press: 0x2223_132b, accent: 0xffb9_3173, on_accent: 0xffff_ffff, button: 0xff23_132b, on_button: 0xffff_ffff, sub: 0xff50_3253, sky: [0xffff_e8e8, 0xffff_c6cd, 0xfffc_9ab4], ok: 0xff23_733a, warn: 0xff8f_5f00, bad: 0xffb3_261e },
        (Accent::Rose, true) => Palette { bg: 0xff18_121f, raised: 0xff25_1a2e, field: 0x1cff_ffff, ink: 0xfffd_edf0, ink2: 0xffcc_b9cc, ink3: 0xffa3_91a6, hover: 0x16ff_e9ed, press: 0x28ff_e9ed, accent: 0xfffd_89a7, on_accent: 0xff23_132b, button: 0xffff_dadd, on_button: 0xff23_132b, sub: 0xfff3_d4e0, sky: [0xff25_1638, 0xff68_2a62, 0xffd8_5684], ok: 0xff7f_d39a, warn: 0xfff0_bd5a, bad: 0xffff_9d92 },
        (Accent::Violet, false) => Palette { bg: 0xffff_ffff, raised: 0xfff9_f1fc, field: 0xb3ff_ffff, ink: 0xff0c_1a32, ink2: 0xff40_536e, ink3: 0xff56_657e, hover: 0x120c_1a32, press: 0x220c_1a32, accent: 0xff85_4bc4, on_accent: 0xffff_ffff, button: 0xff0c_1a32, on_button: 0xffff_ffff, sub: 0xff32_3c62, sky: [0xfff8_e8f9, 0xffea_caf5, 0xffd4_a6f6], ok: 0xff23_733a, warn: 0xff8f_5f00, bad: 0xffb3_261e },
        (Accent::Violet, true) => Palette { bg: 0xff0c_1621, raised: 0xff13_2032, field: 0x1cff_ffff, ink: 0xfff5_effb, ink2: 0xffb9_bfd6, ink3: 0xff8e_98af, hover: 0x16f5_ebfc, press: 0x28f5_ebfc, accent: 0xffd0_97f5, on_accent: 0xff0c_1a32, button: 0xfff2_dcf7, on_button: 0xff0c_1a32, sub: 0xffe1_d9f4, sky: [0xff01_203b, 0xff3b_3c83, 0xffa7_69d7], ok: 0xff7f_d39a, warn: 0xfff0_bd5a, bad: 0xffff_9d92 },
        (Accent::Ocean, false) => Palette { bg: 0xffff_ffff, raised: 0xffef_f5ff, field: 0xb3ff_ffff, ink: 0xff00_2023, ink2: 0xff2c_5b5e, ink3: 0xff45_6c71, hover: 0x1200_2023, press: 0x2200_2023, accent: 0xff04_73bc, on_accent: 0xffff_ffff, button: 0xff00_2023, on_button: 0xffff_ffff, sub: 0xff03_4754, sky: [0xffe7_eeff, 0xffc2_d8ff, 0xff8e_bffe], ok: 0xff23_733a, warn: 0xff8f_5f00, bad: 0xffb3_261e },
        (Accent::Ocean, true) => Palette { bg: 0xff04_1919, raised: 0xff03_2527, field: 0x1cff_ffff, ink: 0xffea_f3fe, ink2: 0xffaa_c6ce, ink3: 0xff7e_9ea5, hover: 0x16e6_f0ff, press: 0x28e6_f0ff, accent: 0xff7e_b5ff, on_accent: 0xff00_2023, button: 0xffd8_e5ff, on_button: 0xff00_2023, sub: 0xffca_e1f5, sky: [0xff00_2424, 0xff02_4e63, 0xff2f_8bec], ok: 0xff7f_d39a, warn: 0xfff0_bd5a, bad: 0xffff_9d92 },
        (Accent::Forest, false) => Palette { bg: 0xffff_ffff, raised: 0xffeb_f8f2, field: 0xb3ff_ffff, ink: 0xff1c_1d00, ink2: 0xff55_5432, ink3: 0xff64_6749, hover: 0x121c_1d00, press: 0x221c_1d00, accent: 0xff02_8544, on_accent: 0xffff_ffff, button: 0xff1c_1d00, on_button: 0xffff_ffff, sub: 0xff3a_4418, sky: [0xffdc_f5ec, 0xffac_e6ce, 0xff6e_d4a2], ok: 0xff23_733a, warn: 0xff8f_5f00, bad: 0xffb3_261e },
        (Accent::Forest, true) => Palette { bg: 0xff17_1507, raised: 0xff22_2109, field: 0x1cff_ffff, ink: 0xffe8_f6ee, ink2: 0xffbc_c4ad, ink3: 0xff96_9b82, hover: 0x16e2_f5ea, press: 0x28e2_f5ea, accent: 0xff49_ce95, on_accent: 0xff1c_1d00, button: 0xffc9_efe0, on_button: 0xff1c_1d00, sub: 0xffce_e5d1, sky: [0xff25_1f00, 0xff34_5002, 0xff09_a467], ok: 0xff7f_d39a, warn: 0xfff0_bd5a, bad: 0xffff_9d92 },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_the_look() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("new").join("settings.json");
        assert_eq!(Settings::load_from(&path), Settings::default());
        let mine = Settings { theme: Theme::Light, accent: Accent::Ocean, check_updates: false };
        mine.save_to(&path).unwrap();
        assert_eq!(Settings::load_from(&path), mine);
        // Written before there were updates.
        fs::write(&path, r#"{"theme":"light"}"#).unwrap();
        assert!(Settings::load_from(&path).check_updates);
        fs::write(&path, "{oops").unwrap();
        assert_eq!(Settings::load_from(&path), Settings::default());
    }
}
