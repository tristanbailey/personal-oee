//! The prototype's colours as an egui theme, for light and dark mode (D-46).
//!
//! Text is always `ink` (or `muted`); the status colours go on fills, outlines
//! and dots. The soft pairs are too close in brightness to carry coloured text
//! (amber on pale amber is under 3:1 in light mode), and the tests below hold
//! the pairs that are used to their contrast.

use eframe::egui::{self, Color32, Stroke, Visuals};
pub use oee_store::settings::ThemeChoice;

pub const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub bg: Color32,
    pub surface: Color32,
    pub ink: Color32,
    pub muted: Color32,
    pub line: Color32,
    pub accent: Color32,
    pub work: Color32,
    pub work_soft: Color32,
    pub down: Color32,
    pub down_soft: Color32,
    pub plan: Color32,
    pub plan_soft: Color32,
    pub change: Color32,
    pub change_soft: Color32,
    pub rework: Color32,
    /// Text on a solid `work` or `down` fill (white on light, dark ink on dark).
    pub on_fill: Color32,
    /// Text on the `accent` fill.
    pub on_accent: Color32,
    /// Fill of the OEE tile, and the text on it.
    pub hero: Color32,
    pub on_hero: Color32,
    /// Draw tiles, cells and widgets with thick ink outlines (the Tower look).
    pub ink_outlines: bool,
}

pub const LIGHT: Palette = Palette {
    bg: rgb(0xeef0ef),
    surface: rgb(0xffffff),
    ink: rgb(0x15191a),
    muted: rgb(0x5b6466),
    line: rgb(0xd3d8d6),
    accent: rgb(0xd9a400),
    work: rgb(0x1d8048),
    work_soft: rgb(0xdcefe3),
    down: rgb(0xc2352b),
    down_soft: rgb(0xf7dfdc),
    plan: rgb(0x44689c),
    plan_soft: rgb(0xdfe7f2),
    change: rgb(0xc47f00),
    change_soft: rgb(0xf6ead2),
    rework: rgb(0x7a4cae),
    on_fill: rgb(0xffffff),
    on_accent: rgb(0x15191a),
    hero: rgb(0x15191a),
    on_hero: rgb(0xeef0ef),
    ink_outlines: false,
};

pub const DARK: Palette = Palette {
    bg: rgb(0x111415),
    surface: rgb(0x1a1e1f),
    ink: rgb(0xe6ebe9),
    muted: rgb(0x96a1a2),
    line: rgb(0x2e3536),
    accent: rgb(0xf0c22e),
    work: rgb(0x46b874),
    work_soft: rgb(0x183a26),
    down: rgb(0xef5b50),
    down_soft: rgb(0x4a1f1c),
    plan: rgb(0x84a6dc),
    plan_soft: rgb(0x1e2b3e),
    change: rgb(0xf0a62a),
    change_soft: rgb(0x3e2e10),
    rework: rgb(0xb08ae6),
    on_fill: rgb(0x15191a),
    on_accent: rgb(0x15191a),
    hero: rgb(0xe6ebe9),
    on_hero: rgb(0x111415),
    ink_outlines: false,
};

/// Trial theme from the Chants of Sennaar style exploration: cream paper,
/// dark ink outlines, teal / terracotta / ochre / lilac. Light only. Picked
/// in Settings, or forced with `PERSONAL_OEE_THEME=tower`.
pub const TOWER: Palette = Palette {
    bg: rgb(0xf3e7cf),
    surface: rgb(0xfbf4e4),
    ink: rgb(0x2a2320),
    muted: rgb(0x5a4b40),
    line: rgb(0xd9c7a3),
    accent: rgb(0xe3a73f),
    work: rgb(0x24646a),
    work_soft: rgb(0xa9d4d1),
    down: rgb(0xa6432b),
    down_soft: rgb(0xf0a988),
    plan: rgb(0x6a55a0),
    plan_soft: rgb(0xe6dcf0),
    change: rgb(0x9a6a0a),
    change_soft: rgb(0xf2d08a),
    rework: rgb(0x7a5aa8),
    on_fill: rgb(0xfbf4e4),
    on_accent: rgb(0x2a2320),
    hero: rgb(0x1c5257),
    on_hero: rgb(0xfbf4e4),
    ink_outlines: true,
};

static TOWER_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// True while the Tower theme is in use.
pub fn tower_on() -> bool {
    TOWER_ON.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn palette(dark: bool) -> Palette {
    if tower_on() {
        TOWER
    } else if dark {
        DARK
    } else {
        LIGHT
    }
}

/// The palette for whatever theme the UI is drawing in.
pub fn of(ui: &egui::Ui) -> Palette {
    palette(ui.visuals().dark_mode)
}

fn visuals(p: &Palette, base: Visuals) -> Visuals {
    let mut v = base;
    v.panel_fill = p.bg;
    v.window_fill = p.surface;
    v.extreme_bg_color = p.surface;
    v.faint_bg_color = p.surface;
    v.override_text_color = Some(p.ink);
    v.hyperlink_color = p.plan;
    v.window_stroke = Stroke::new(1.0_f32, p.line);
    v.selection.bg_fill = p.accent;
    v.selection.stroke = Stroke::new(1.0_f32, p.on_accent);
    for w in [
        &mut v.widgets.noninteractive,
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.bg_stroke = Stroke::new(1.0_f32, p.line);
        w.fg_stroke.color = p.ink;
    }
    v.widgets.inactive.weak_bg_fill = p.surface;
    v.widgets.inactive.bg_fill = p.surface;
    if p.ink_outlines {
        v.window_stroke = Stroke::new(2.0_f32, p.ink);
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.5_f32, p.ink);
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
            w.bg_stroke = Stroke::new(2.0_f32, p.ink);
            w.rounding = egui::Rounding::same(6.0);
        }
        v.widgets.hovered.weak_bg_fill = p.accent;
        v.widgets.hovered.bg_fill = p.accent;
    }
    v
}

/// Install the chosen theme (Settings, D-44). `PERSONAL_OEE_THEME`, when set
/// to a theme name, wins over the saved choice so a theme can be forced for
/// testing. Safe to call again when the choice changes.
pub fn apply(ctx: &egui::Context, saved: ThemeChoice) {
    let choice = chosen(std::env::var(THEME_ENV).ok().as_deref(), saved);
    let tower = choice == ThemeChoice::Tower;
    TOWER_ON.store(tower, std::sync::atomic::Ordering::Relaxed);
    if tower {
        ctx.set_theme(egui::ThemePreference::Light);
        ctx.set_visuals_of(egui::Theme::Light, visuals(&TOWER, Visuals::light()));
        ctx.set_visuals_of(egui::Theme::Dark, visuals(&TOWER, Visuals::light()));
        return;
    }
    ctx.set_theme(preference(choice));
    ctx.set_visuals_of(egui::Theme::Light, visuals(&LIGHT, Visuals::light()));
    ctx.set_visuals_of(egui::Theme::Dark, visuals(&DARK, Visuals::dark()));
}

pub const THEME_ENV: &str = "PERSONAL_OEE_THEME";

/// The env var's theme if it names one, else the saved choice.
pub fn chosen(env: Option<&str>, saved: ThemeChoice) -> ThemeChoice {
    env.and_then(ThemeChoice::parse).unwrap_or(saved)
}

/// How egui should pick light or dark for a choice (Tower draws light).
pub fn preference(choice: ThemeChoice) -> egui::ThemePreference {
    match choice {
        ThemeChoice::Light | ThemeChoice::Tower => egui::ThemePreference::Light,
        ThemeChoice::Dark => egui::ThemePreference::Dark,
        ThemeChoice::System => egui::ThemePreference::System,
    }
}

/// A line of error text in the theme's red.
pub fn error(ui: &mut egui::Ui, text: &str) {
    let p = of(ui);
    ui.label(egui::RichText::new(text).color(p.down).strong());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(c: Color32) -> f64 {
        let f = |v: u8| {
            let v = f64::from(v) / 255.0;
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * f(c.r()) + 0.7152 * f(c.g()) + 0.0722 * f(c.b())
    }

    /// WCAG contrast ratio.
    fn contrast(a: Color32, b: Color32) -> f64 {
        let (x, y) = (luminance(a), luminance(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    #[test]
    fn the_palettes_use_the_prototype_tokens() {
        assert_eq!(LIGHT.bg, Color32::from_rgb(0xee, 0xf0, 0xef));
        assert_eq!(LIGHT.accent, Color32::from_rgb(0xd9, 0xa4, 0x00));
        assert_eq!(LIGHT.work_soft, Color32::from_rgb(0xdc, 0xef, 0xe3));
        assert_eq!(LIGHT.rework, Color32::from_rgb(0x7a, 0x4c, 0xae));
        assert_eq!(DARK.bg, Color32::from_rgb(0x11, 0x14, 0x15));
        assert_eq!(DARK.down, Color32::from_rgb(0xef, 0x5b, 0x50));
        assert_eq!(DARK.change_soft, Color32::from_rgb(0x3e, 0x2e, 0x10));
        assert_eq!(palette(true), DARK);
        assert_eq!(palette(false), LIGHT);
    }

    #[test]
    fn text_has_readable_contrast_everywhere_it_is_drawn() {
        for (name, p) in [("light", LIGHT), ("dark", DARK), ("tower", TOWER)] {
            // Body text on the window and on tiles.
            for bg in [p.bg, p.surface] {
                assert!(contrast(p.ink, bg) >= 7.0, "{name} ink on page");
            }
            assert!(contrast(p.muted, p.bg) >= 4.5, "{name} muted on bg");
            // Ink on every soft fill (grid cells, pills, banners).
            for soft in [p.work_soft, p.down_soft, p.plan_soft, p.change_soft] {
                assert!(contrast(p.ink, soft) >= 7.0, "{name} ink on soft fill");
            }
            // Button text on solid fills, and the selected tab.
            for fill in [p.work, p.down] {
                assert!(contrast(p.on_fill, fill) >= 4.5, "{name} text on button");
            }
            assert!(contrast(p.on_accent, p.accent) >= 7.0, "{name} text on accent");
            // The OEE tile is the ink colour with the page colour on top.
            assert!(contrast(p.bg, p.ink) >= 7.0, "{name} page on ink");
            assert!(contrast(p.on_hero, p.hero) >= 7.0, "{name} OEE tile");
        }
    }

    #[test]
    fn status_colours_stand_out_from_their_soft_fills_as_outlines() {
        // Outlines and dots only need to be visible, not read.
        for p in [LIGHT, DARK, TOWER] {
            for (strong, soft) in [
                (p.work, p.work_soft),
                (p.down, p.down_soft),
                (p.plan, p.plan_soft),
                (p.change, p.change_soft),
            ] {
                assert!(contrast(strong, soft) >= 2.5);
            }
            assert!(contrast(p.rework, p.surface) >= 4.5);
        }
    }

    #[test]
    fn the_saved_theme_is_used_unless_the_env_var_forces_one() {
        let saved = ThemeChoice::Tower;
        assert_eq!(chosen(Some("dark"), saved), ThemeChoice::Dark);
        assert_eq!(chosen(Some("light"), saved), ThemeChoice::Light);
        assert_eq!(chosen(Some("system"), saved), ThemeChoice::System);
        assert_eq!(chosen(None, saved), ThemeChoice::Tower);
        assert_eq!(chosen(Some("rubbish"), ThemeChoice::Dark), ThemeChoice::Dark);
        assert_eq!(preference(ThemeChoice::Dark), egui::ThemePreference::Dark);
        assert_eq!(preference(ThemeChoice::Tower), egui::ThemePreference::Light);
        assert_eq!(preference(ThemeChoice::System), egui::ThemePreference::System);
    }

    #[test]
    fn the_default_themes_keep_their_oee_tile() {
        // Without Tower the OEE tile is unchanged: ink fill, page-colour text.
        assert_eq!((LIGHT.hero, LIGHT.on_hero), (LIGHT.ink, LIGHT.bg));
        assert_eq!((DARK.hero, DARK.on_hero), (DARK.ink, DARK.bg));
        assert!(!LIGHT.ink_outlines && !DARK.ink_outlines && TOWER.ink_outlines);
    }

    #[test]
    fn the_theme_visuals_use_the_palette() {
        let v = visuals(&LIGHT, Visuals::light());
        assert_eq!(v.panel_fill, LIGHT.bg);
        assert_eq!(v.window_fill, LIGHT.surface);
        assert_eq!(v.selection.bg_fill, LIGHT.accent);
        assert_eq!(v.override_text_color, Some(LIGHT.ink));
        let d = visuals(&DARK, Visuals::dark());
        assert_eq!(d.panel_fill, DARK.bg);
        assert!(d.dark_mode);
    }
}
