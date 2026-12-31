//! Playback speed for the bar's SPEED menu: the steps, the ticks under them (0.1x-4x on a log scale, so 0.1-1x gets
//! as much room as 1-4x, sticking a little at each step) and the typed box. The website's player uses the same rules.
pub const SLOW: f64 = 0.1;
pub const FAST: f64 = 4.0;
const STEPS: [f64; 8] = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 3.0];

/// two decimals, inside 0.1-4
pub fn clamp(x: f64) -> f64 {
    (x.clamp(SLOW, FAST) * 100.0).round() / 100.0
}
/// where a speed sits on the ticks, 0..1
pub fn pos(x: f64) -> f32 {
    ((x / SLOW).ln() / (FAST / SLOW).ln()) as f32
}
/// the speed at a place on the ticks; near a step = that step
pub fn from_pos(p: f64) -> f64 {
    let x = SLOW * (FAST / SLOW).powf(p.clamp(0.0, 1.0));
    STEPS.iter().copied().find(|s| (x - s).abs() / s < 0.04).unwrap_or_else(|| clamp(x))
}
/// "speed:0.57" (a step or the box; a comma and a trailing × work too) or "speedpos:0.43" (the ticks)
pub fn parse(cmd: &str) -> Option<f64> {
    if let Some(v) = cmd.strip_prefix("speed:") {
        v.trim().trim_end_matches(['×', 'x', 'X']).trim().replace(',', ".").parse::<f64>().ok().filter(|x| x.is_finite() && *x > 0.0).map(clamp)
    } else if let Some(v) = cmd.strip_prefix("speedpos:") {
        v.trim().parse::<f64>().ok().filter(|x| x.is_finite()).map(from_pos)
    } else {
        None
    }
}

/// while Space or the mouse is held: 2x, or twice of what is faster than that already
pub fn held(now: f32) -> f32 {
    if now < 2.0 { 2.0 } else { (now * 2.0).min(4.0) }
}

/// "2x >>" in a small dark pill at the top of the video, as mpv draws it (ASS; the same as in player.slint). `w` = the video's width in px
pub fn pill(x: f32, w: f64) -> String {
    let (l, r, t, b) = ((w / 2.0).round() - 30.0, (w / 2.0).round() + 30.0, 14.0, 40.0);
    let (rad, k) = (13.0, 7.2); // round ends: k = how far a curve's handles reach
    let (li, ri, mid) = (l + rad, r - rad, (t + b) / 2.0);
    let shape = format!("m {li} {t} l {ri} {t} b {} {t} {r} {} {r} {mid} b {r} {} {} {b} {ri} {b} l {li} {b} b {} {b} {l} {} {l} {mid} b {l} {} {} {t} {li} {t}", ri + k, mid - k, mid + k, ri + k, li - k, mid + k, mid - k, li - k);
    let (a, up, down) = (l + 34.0, mid - 4.5, mid + 4.5);
    let arrows = format!("m {a} {up} l {} {mid} {a} {down} m {} {up} l {} {mid} {} {down}", a + 7.5, a + 7.5, a + 15.0, a + 7.5);
    let draw = "\\an7\\pos(0,0)\\bord0\\shad0\\p1";
    format!("{{{draw}\\1c&H000000&\\1a&H61&}}{shape}\n{{\\an4\\pos({},{mid})\\bord0\\shad0\\fnSegoe UI\\b1\\fs17\\1c&HFFFFFF&}}{x}x\n{{{draw}\\1c&HFFFFFF&}}{arrows}", l + 11.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn speeds() {
        assert_eq!(parse("speed:0.57"), Some(0.57));
        assert_eq!(parse("speed:0,3"), Some(0.3));
        assert_eq!(parse("speed:1.25×"), Some(1.25)); // the box shows "1.25×"
        assert_eq!(parse("speed:9"), Some(4.0));
        assert_eq!(parse("speed:0.01"), Some(0.1));
        assert_eq!(parse("speed:abc"), None);
        assert_eq!(parse("speed:-1"), None);
        assert_eq!(parse("speedpos:0"), Some(0.1));
        assert_eq!(parse("speedpos:1"), Some(4.0));
        assert_eq!(from_pos(pos(1.0) as f64), 1.0);
        assert_eq!(from_pos(pos(1.02) as f64), 1.0); // sticks at the step
        assert!((pos(1.0) - 0.624).abs() < 0.01);
    }
}
