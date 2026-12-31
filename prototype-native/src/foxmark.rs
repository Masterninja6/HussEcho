//! HussEcho's logo at the top left, an H with its echo: the white H on a tile in the look's colour. It is the logo's own drawing
//! with other colours (drawn from Slint's shapes, thin parts came out too thick at 28 px). lib_color.rs `logo` puts it in the window.
use crate::settings::{mix, rel_lum, Palette};

const DRAWING: &str = include_str!("../../assets/icons/drawings/bright.svg");
/// the two colours the drawing was made in
const DRAWN_IN: (&str, &str) = ("#8b6cff", "#6a4cf5");

/// the colours of one drawing: body, band and outer ear, inner ear, tail's tip, eye, gap under the chin, shadow, tile from / to,
/// hill, near hill
#[derive(Clone, PartialEq, Debug)]
pub struct Look {
    c: [String; 11],
}

/// darker in small steps until the white H can be seen on it: some colours are nearly white
fn cap(h: &str, most: f32) -> String {
    let mut h = h.to_string();
    for _ in 0..200 {
        if rel_lum(&h) <= most {
            break;
        }
        h = mix(&h, "#000000", 0.03);
    }
    h
}

pub fn look(p: &Palette) -> Look {
    of(&mix(&p.accent_hex, "#ffffff", 0.15), &p.accent_hex)
}

fn of(from: &str, to: &str) -> Look {
    let (from, to) = (cap(from, 0.5), cap(to, 0.36));
    let paler = |by: f32| mix(&from, "#ffffff", by);
    let darker = |by: f32| mix(&to, "#000000", by);
    let inner = mix(&to, "#ffffff", 0.12);
    Look { c: ["#ffffff".into(), paler(0.55), inner, paler(0.42), darker(0.72), darker(0.6), darker(0.7), paler(0.04), darker(0.06), darker(0.1), darker(0.24)] }
}

/// The drawing in these colours. Each colour in the file gets its new one in a single pass, so a new colour that happens to be an
/// old one isn't changed twice.
pub fn drawn(l: &Look) -> String {
    let was = of(DRAWN_IN.0, DRAWN_IN.1).c;
    let mut parts = DRAWING.split('#');
    let mut out = parts.next().unwrap_or_default().to_string();
    for part in parts {
        out.push('#');
        match part.get(..6).and_then(|c| was.iter().position(|w| w[1..] == *c)) {
            Some(i) => {
                out.push_str(&l.c[i][1..]);
                out.push_str(&part[6..]);
            }
            None => out.push_str(part),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn in_colour(accent: &str) -> Look {
        look(&crate::settings::theme_vars("flat", accent, "#101014", ""))
    }
    fn contrast(a: &str, b: &str) -> f32 {
        let (a, b) = (rel_lum(a) + 0.05, rel_lum(b) + 0.05);
        a.max(b) / a.min(b)
    }

    #[test]
    fn every_colour_of_the_drawing_is_known() {
        let l = of(DRAWN_IN.0, DRAWN_IN.1);
        assert_eq!(drawn(&l), DRAWING);
        for c in &l.c {
            assert!(DRAWING.contains(c.as_str()), "{c} isn't in the drawing any more");
        }
    }

    #[test]
    fn another_colour_leaves_nothing_of_the_old_one() {
        for accent in [crate::look::ACCENT, "#f07a1a", "#e4e4e7"] {
            let svg = drawn(&in_colour(accent));
            for c in of(DRAWN_IN.0, DRAWN_IN.1).c.iter().filter(|c| *c != "#ffffff") {
                assert!(!svg.contains(c.as_str()), "{accent} still has {c}");
            }
            assert!(slint::Image::load_from_svg_data(svg.as_bytes()).is_ok());
        }
    }

    #[test]
    fn the_h_stands_out_in_any_colour() {
        for accent in ["#ffffff", "#ffff00", "#000000", "#e03232", crate::look::ACCENT] {
            let f = in_colour(accent);
            assert!(contrast(&f.c[0], &f.c[7]) > 1.8 && contrast(&f.c[0], &f.c[8]) > 2.4, "{accent}");
        }
    }
}
