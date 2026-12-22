//! The app's theme: the prototype's colours (`ui-prototype/css/app.css`),
//! light and dark. Neutral steel panels, safety orange for the one next
//! action, and colours of their own for what is told apart by hue: one per
//! order (its bin's colour, everywhere a piece appears), the felt of the
//! cutting bed, and the machine's tools.
//!
//! damascene's stock palettes have one accent hue and four status hues;
//! these colours are tokens of this palette ([`Palette::with_token`]), so
//! the lint knows them for theme colours, and each resolves to its light or
//! dark value with the rest.

use damascene_core::prelude::*;
use damascene_core::theme::palette::Palette;

/// The theme, light or dark.
pub fn theme(dark: bool) -> Theme {
    let palette = if dark {
        dark_palette()
    } else {
        light_palette()
    };
    let base = if dark {
        Theme::damascene_dark()
    } else {
        Theme::damascene_light()
    };
    base.with_palette(palette)
}

const fn c(name: &'static str, rgb: u32) -> Color {
    Color::srgb_token(name, (rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, 255)
}

/// The order colours: one per order, by its running number, so a piece's
/// colour names its bin. The same in light and dark: they fill pieces and
/// dots, never text.
pub const ORDER_COLORS: [Color; 12] = [
    c("order-0", 0xe76f51),
    c("order-1", 0x2a9d8f),
    c("order-2", 0xe9c46a),
    c("order-3", 0x8e6cc0),
    c("order-4", 0x4ea8de),
    c("order-5", 0xf4a261),
    c("order-6", 0x90be6d),
    c("order-7", 0xd65780),
    c("order-8", 0x43aa8b),
    c("order-9", 0xb08968),
    c("order-10", 0x577590),
    c("order-11", 0xf28482),
];

/// The colour of the order with running number `seq` (from 1).
pub fn order_color(seq: u32) -> Color {
    ORDER_COLORS[(seq.max(1) as usize - 1) % ORDER_COLORS.len()]
}

/// The cutting bed's felt, under the fabric on the canvas: dark in both
/// themes, as the real one is.
pub const FELT: Color = c("felt", 0x2a2d30);

/// What lies past the end of the roll, hatched over the felt.
pub const FELT_PAST: Color = c("felt-past", 0x3b3f43);

/// The fabric on the bed, until fabrics have colours of their own (the
/// fabric record has none yet).
pub const FABRIC: Color = c("fabric", 0xc9ced2);

/// A piece's outline on the canvas.
pub const PIECE_EDGE: Color = c("piece-edge", 0x1b1e21);

fn with_app_tokens(mut p: Palette) -> Palette {
    for color in ORDER_COLORS
        .iter()
        .chain([&FELT, &FELT_PAST, &FABRIC, &PIECE_EDGE])
    {
        p = p.with_token(color.token.expect("an app colour is a token"), *color);
    }
    p
}

fn light_palette() -> Palette {
    let mut p = Palette::damascene_light();
    p.background = c("background", 0xe6e9eb);
    p.foreground = c("foreground", 0x14171a);
    p.card = c("card", 0xffffff);
    p.card_foreground = c("card-foreground", 0x14171a);
    p.popover = c("popover", 0xffffff);
    p.popover_foreground = c("popover-foreground", 0x14171a);
    p.primary = c("primary", 0xc2410c);
    p.primary_foreground = c("primary-foreground", 0xffffff);
    p.primary_tint_foreground = Some(c("primary-tint-foreground", 0x9a3412));
    p.secondary = c("secondary", 0xf3f5f6);
    p.secondary_foreground = c("secondary-foreground", 0x14171a);
    p.muted = c("muted", 0xf3f5f6);
    p.muted_foreground = c("muted-foreground", 0x4f5962);
    p.accent = c("accent", 0xeceff1);
    p.accent_foreground = c("accent-foreground", 0x14171a);
    p.destructive = c("destructive", 0xc0262d);
    p.destructive_foreground = c("destructive-foreground", 0xffffff);
    p.destructive_tint_foreground = c("destructive-tint-foreground", 0xa61f26);
    p.border = c("border", 0xd3d8dc);
    p.input = c("input", 0xbcc3c9);
    p.ring = c("ring", 0x0b5cd5);
    p.success = c("success", 0x1f7a39);
    p.success_foreground = c("success-foreground", 0xffffff);
    p.success_tint_foreground = c("success-tint-foreground", 0x1a6a31);
    p.warning = c("warning", 0x9a5800);
    p.warning_foreground = c("warning-foreground", 0xffffff);
    p.warning_tint_foreground = c("warning-tint-foreground", 0x8a4f00);
    p.info = c("info", 0x0b5cd5);
    p.info_foreground = c("info-foreground", 0xffffff);
    p.info_tint_foreground = c("info-tint-foreground", 0x0a52be);
    p.link_foreground = c("link-foreground", 0x0a52be);
    with_app_tokens(p)
}

fn dark_palette() -> Palette {
    let mut p = Palette::damascene_dark();
    p.background = c("background", 0x111315);
    p.foreground = c("foreground", 0xe7e9eb);
    p.card = c("card", 0x1a1d20);
    p.card_foreground = c("card-foreground", 0xe7e9eb);
    p.popover = c("popover", 0x1f2326);
    p.popover_foreground = c("popover-foreground", 0xe7e9eb);
    p.primary = c("primary", 0xff8a4c);
    p.primary_foreground = c("primary-foreground", 0x1b0c03);
    p.primary_tint_foreground = Some(c("primary-tint-foreground", 0xffae81));
    p.secondary = c("secondary", 0x22262a);
    p.secondary_foreground = c("secondary-foreground", 0xe7e9eb);
    p.muted = c("muted", 0x22262a);
    p.muted_foreground = c("muted-foreground", 0x9ba4ac);
    p.accent = c("accent", 0x2a2f34);
    p.accent_foreground = c("accent-foreground", 0xe7e9eb);
    p.destructive = c("destructive", 0xff7d75);
    p.destructive_foreground = c("destructive-foreground", 0x2a0705);
    p.destructive_tint_foreground = c("destructive-tint-foreground", 0xffa7a2);
    p.border = c("border", 0x30353a);
    p.input = c("input", 0x41474d);
    p.ring = c("ring", 0x7ab0ff);
    p.success = c("success", 0x62d085);
    p.success_foreground = c("success-foreground", 0x05170b);
    p.success_tint_foreground = c("success-tint-foreground", 0x87dfa3);
    p.warning = c("warning", 0xf2b450);
    p.warning_foreground = c("warning-foreground", 0x1d1303);
    p.warning_tint_foreground = c("warning-tint-foreground", 0xf5c77b);
    p.info = c("info", 0x7ab0ff);
    p.info_foreground = c("info-foreground", 0x05101f);
    p.info_tint_foreground = c("info-tint-foreground", 0xa1c8ff);
    p.link_foreground = c("link-foreground", 0x8dbcff);
    with_app_tokens(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn linear(c: f32) -> f32 {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }

    fn light(c: Color) -> [f32; 3] {
        [linear(c.r), linear(c.g), linear(c.b)]
    }

    fn luminance(rgb: [f32; 3]) -> f32 {
        0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]
    }

    /// Text in a status's tint foreground on that status's tinted fill (an
    /// alert, a tinted row or badge: the status colour at 38/255 over a
    /// surface, blended in linear light, as damascene draws it and its lint
    /// measures it) reaches AA, on every surface, in both palettes.
    #[test]
    fn text_on_a_tint_reaches_aa_in_both_palettes() {
        for (name, p) in [("light", light_palette()), ("dark", dark_palette())] {
            let tints = [
                (
                    "primary",
                    p.primary,
                    p.primary_tint_foreground.expect("set"),
                ),
                ("destructive", p.destructive, p.destructive_tint_foreground),
                ("success", p.success, p.success_tint_foreground),
                ("warning", p.warning, p.warning_tint_foreground),
                ("info", p.info, p.info_tint_foreground),
            ];
            for (surface, under) in [
                ("card", p.card),
                ("background", p.background),
                ("muted", p.muted),
            ] {
                for (status, tint, text) in tints {
                    let a = 38.0 / 255.0;
                    let (t, u) = (light(tint), light(under));
                    let fill = [0, 1, 2].map(|i| t[i] * a + u[i] * (1.0 - a));
                    let (x, y) = (luminance(light(text)), luminance(fill));
                    let ratio = (x.max(y) + 0.05) / (x.min(y) + 0.05);
                    assert!(
                        ratio >= 4.5,
                        "{name}: {status} text on its tint over {surface} is {ratio:.2}:1"
                    );
                }
            }
        }
    }
}
