//! What Arabic needs beyond words (28 Dec 2026), asked by `i18n::tr`: the form of a counted noun, and marks that keep a line in the right
//! order when a game's name or a key stands in it.
//!
//! COUNT FORMS: Arabic writes "one clip", "two clips", "3 clips", "11 clips" and "100 clips" differently. A translation writes
//! `{1|one|two|3 to 10|11 to 99|the rest}`, with # for the number and 1 = the first {} of the English text:
//!     "{} clip{} saved" -> "تم حفظ {1|مقطع واحد|مقطعين|# مقاطع|# مقطعًا|# مقطع}"
//! Any language's pack may use it. Echo versions from before this file show the braces, so not in the packs they download.

const RIGHT: char = '\u{2067}'; // what follows reads from right to left, up to END
const LEFT: char = '\u{2066}'; // the same from left to right
const END: char = '\u{2069}';
const FROM_LEFT: char = '\u{200E}'; // makes the line itself start on the left, where the window has its icons

/// the translation with its count forms filled in from `caps` (the {} parts of the English text, in order)
pub fn counted(tr: &str, caps: &[String]) -> String {
    let (mut out, mut rest) = (String::new(), tr);
    while let Some(at) = rest.find('{') {
        let end = rest[at..].find('}').map(|e| at + e);
        let forms = end.and_then(|end| {
            let mut f = rest[at + 1..end].split('|');
            let n: usize = f.next()?.parse().ok()?;
            let forms: Vec<&str> = f.collect();
            (forms.len() == 5).then_some((caps.get(n.checked_sub(1)?)?, forms))
        });
        let (Some(end), Some((cap, forms))) = (end, forms) else {
            out.push_str(&rest[..at + 1]);
            rest = &rest[at + 1..];
            continue;
        };
        out.push_str(&rest[..at]);
        out.push_str(&forms[which(cap)].replace('#', cap));
        rest = &rest[end + 1..];
    }
    out + rest
}

/// Unicode's plural rules for Arabic. A part that is no whole number ("1.5", "many") takes the last form
fn which(n: &str) -> usize {
    match plain(n).replace([',', '\u{a0}'], "").parse::<u64>() {
        Ok(1) => 0,
        Ok(2) => 1,
        Ok(n) if (3..=10).contains(&(n % 100)) => 2,
        Ok(n) if (11..=99).contains(&(n % 100)) => 3,
        _ => 4,
    }
}

fn arabic(s: &str) -> bool {
    s.chars().any(|c| matches!(c, '\u{0620}'..='\u{064A}'))
}

/// A filled-in part as it stands in an Arabic line: "Valorant.mp4 (2)", "30 – 60" and "12.5 GB" keep their own order. A plain number needs nothing
pub fn part(s: &str) -> String {
    if arabic(s) {
        return s.replace(&format!("{FROM_LEFT}{RIGHT}"), &RIGHT.to_string());
    }
    // "{}" = a place that is filled in later (`tr_with`): marked, a date in there would read from left to right
    if s.is_empty() || s == "{}" || s.chars().all(|c| c.is_ascii_digit()) { s.to_string() } else { format!("{LEFT}{s}{END}") }
}

/// "60 fps", "~82 MB", "+4" and "2026-12-27" inside an Arabic line, each kept in its own order: without marks the number after an Arabic
/// word jumps to the other side of its unit ("fps 60")
fn units(l: &str) -> String {
    // a text that was translated by itself and now stands inside another one starts nothing on the left any more
    let c: Vec<char> = versions(&l.replace(&format!("{FROM_LEFT}{RIGHT}"), &RIGHT.to_string())).chars().collect();
    let (mut out, mut run, mut depth) = (String::new(), String::new(), 0);
    for (i, &x) in c.iter().enumerate() {
        let (before, after) = (i.checked_sub(1).map_or(' ', |p| c[p]), c.get(i + 1).copied().unwrap_or(' '));
        let ends = match x {
            '\u{0600}'..='\u{06FF}' | '·' | '«' | '»' | LEFT | RIGHT | END => true,
            '←' | '→' => before != '+',
            '.' | ',' | ':' | '!' | '?' => after == ' ',
            '-' | '–' | '=' => before == ' ' && after == ' ',
            _ => false,
        };
        if depth == 0 && !ends {
            run.push(x);
            continue;
        }
        out.push_str(&unit(&std::mem::take(&mut run)));
        depth += matches!(x, LEFT | RIGHT) as i32 - (x == END) as i32;
        out.push(x);
    }
    out + &unit(&run)
}

/// "Echo" and a filled-in version are one name: marked apart, the number stood in front ("99.0.0 Echo"). Not with "Echo 5 GB", those are two things
fn versions(l: &str) -> String {
    let (mut out, mut rest) = (String::new(), l);
    while let Some(at) = rest.find(LEFT) {
        let after = &rest[at + LEFT.len_utf8()..];
        let value = after.split(END).next().unwrap_or("");
        let version = value.starts_with(|c: char| c.is_ascii_digit()) && value.matches('.').count() > 1 && !value.contains(' ');
        let before = &rest[..at];
        let word = before.strip_suffix(' ').map_or(0, |b| b.len() - b.trim_end_matches(|c: char| c.is_ascii_alphabetic()).len());
        if version && word > 0 {
            let cut = before.len() - 1 - word;
            out.push_str(&format!("{}{LEFT}{}", &before[..cut], &before[cut..]));
        } else {
            out.push_str(&rest[..at + LEFT.len_utf8()]);
        }
        rest = after;
    }
    out + rest
}

/// one stretch without Arabic letters: marked when it has a number with something at it, or a key with an arrow ("Shift+→")
fn unit(run: &str) -> String {
    let mut start = run.find(|c: char| c.is_alphanumeric() || matches!(c, '~' | '≈' | '+')).unwrap_or(run.len());
    let option = run[..start].ends_with(" -") || &run[..start] == "-"; // a start option of a game: "-novid"
    start -= option as usize;
    let core = run[start..].trim_end_matches(|c: char| !c.is_alphanumeric() && !matches!(c, '%' | '+' | '→' | '←'));
    let mut end = start + core.len();
    if core.matches('(').count() > core.matches(')').count() && run[end..].starts_with(')') {
        end += 1;
    }
    let core = &run[start..end];
    let number = core.contains(|c: char| c.is_ascii_digit()) && core.contains(|c: char| !c.is_ascii_digit() && !matches!(c, ' ' | '.' | ',' | ':' | '–' | '/'));
    if number || option || core.ends_with(['→', '←']) { format!("{}{LEFT}{core}{END}{}", &run[..start], &run[end..]) } else { run.to_string() }
}

/// A whole text for the window: reads from right to left, and its box still has it on the left like in every other language. Paragraphs and
/// lines each by themselves, because a line break ends the marks
pub fn line(s: &str) -> String {
    if !arabic(s) || s.starts_with(FROM_LEFT) {
        return s.to_string();
    }
    s.split('\n').map(|l| if arabic(l) { format!("{FROM_LEFT}{RIGHT}{}{END}", units(l)) } else { l.to_string() }).collect::<Vec<_>>().join("\n")
}

/// Sentences that were each made by `line`, put together to one text: marked one by one, the second stood to the right of the first
pub fn join(parts: &[String]) -> String {
    let start = format!("{FROM_LEFT}{RIGHT}");
    let bare = |l: &str| l.strip_prefix(start.as_str()).and_then(|x| x.strip_suffix(END)).unwrap_or(l).to_string();
    line(&parts.iter().map(|p| p.split('\n').map(bare).collect::<Vec<_>>().join("\n")).collect::<String>())
}

/// `line` taken off again: for a text that goes into a file name or a search
pub fn plain(s: &str) -> String {
    s.chars().filter(|c| !matches!(*c, RIGHT | LEFT | END | FROM_LEFT)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_version_stays_behind_its_name() {
        let l = |v: &str| line(&format!("جارٍ تنزيل Echo {}…", part(v))).replace([FROM_LEFT, RIGHT], "");
        assert_eq!(l("99.0.0"), format!("جارٍ تنزيل {LEFT}Echo 99.0.0{END}…{END}"));
        assert_eq!(l("2.0.68-beta.2"), format!("جارٍ تنزيل {LEFT}Echo 2.0.68-beta.2{END}…{END}"));
        assert_eq!(l("5 GB"), format!("جارٍ تنزيل Echo {LEFT}5 GB{END}…{END}"));
        assert_eq!(versions(&format!("لديك {LEFT}2.0.1{END}")), format!("لديك {LEFT}2.0.1{END}"));
    }

    #[test]
    fn each_count_gets_its_own_form() {
        let t = "تم حفظ {1|مقطع واحد|مقطعين|# مقاطع|# مقطعًا|# مقطع} في {2}";
        for (n, want) in [("1", "مقطع واحد"), ("2", "مقطعين"), ("3", "3 مقاطع"), ("10", "10 مقاطع"), ("11", "11 مقطعًا"), ("99", "99 مقطعًا"), ("100", "100 مقطع"), ("103", "103 مقاطع"), ("0", "0 مقطع"), ("1,005", "1,005 مقاطع"), ("\u{2066}1,005\u{2069}", "\u{2066}1,005\u{2069} مقاطع"), ("1.5", "1.5 مقطع")] {
            assert_eq!(counted(t, &[n.into(), "Echo".into()]), format!("تم حفظ {want} في {{2}}"));
        }
        for other in ["{} clips", "{1} of {2}", "{", "{9|a|b|c|d|e}", "{1|a|b}"] {
            assert_eq!(counted(other, &["3".into()]), other, "left as it is");
        }
    }

    #[test]
    fn latin_parts_keep_their_order_and_nothing_else_is_marked() {
        assert_eq!(part("12"), "12");
        assert_eq!(part("مقطع"), "مقطع");
        assert_eq!(part("{}"), "{}");
        assert_eq!(part("@plain"), "\u{2066}@plain\u{2069}");
        assert_eq!(part("30 – 60"), "\u{2066}30 – 60\u{2069}");
        assert_eq!(line("Echo Cloud"), "Echo Cloud");
        let l = line("Echo يحفظ المقطع.\n\nF9");
        assert_eq!(l, "\u{200E}\u{2067}Echo يحفظ المقطع.\u{2069}\n\nF9");
        assert_eq!(line(&l), l, "once is enough");
        assert_eq!(plain(&l), "Echo يحفظ المقطع.\n\nF9");
        // [ ] = the marks around a unit
        let seen = |s: &str| units(s).replace(LEFT, "[").replace(END, "]");
        for want in ["الأصلية · [60 fps] · [33 Mbps]", "سريع ([~150 MB])", "[50 GB] أو [1 TB].", "[+4] أخرى", "حتى [50%]", "التالي ([Shift+→])",
                     "12 مقطعًا في Echo", "Echo Cloud و Discord", "من 30 – 60", "منذ [2026-12-27]", "أضف [-novid] في Steam", "حتى [100 %] هنا", "Echo. [5 GB] مجانًا", "9:16 أو 0:42"] {
            assert_eq!(seen(&want.replace(['[', ']'], "")), want);
        }
        assert_eq!(line(&format!("Minecraft · {}", line("قبل 16 ساعة"))), "\u{200E}\u{2067}Minecraft · \u{2067}قبل 16 ساعة\u{2069}\u{2069}");
        assert_eq!(join(&[line("الأولى."), " ".into(), line("ثم 5 GB.")]), line("الأولى. ثم 5 GB."));
        assert_eq!(units("في \u{2066}Clip 2.mp4\u{2069} الآن"), "في \u{2066}Clip 2.mp4\u{2069} الآن", "not marked twice");
    }
}
