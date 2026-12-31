//! The icon a mark on a clip gets, from its name ("Triple kill"): clips brought over from Medal have such marks, and so do clips from the time
//! when Echo saved moments by itself.

pub fn of(label: &str) -> &'static str {
    let l = label.to_ascii_lowercase();
    if l.contains("head") {
        "headshot"
    } else if l.contains("death") || l.contains("you died") || l == "died" {
        "death"
    } else if l.contains("knock") {
        "knock"
    } else if l.contains("arrest") {
        "arrest"
    } else if l.contains("ace") || l.contains("rampage") || l.contains("penta kill") {
        "ace"
    } else if l == "2k" || l == "3k" || l == "4k" || l.contains("double") || l.contains("triple")
        || l.contains("quad") || l.contains("ultra kill") || l.contains("multi-kill")
    {
        "multi"
    } else if l.contains("knife") {
        "knife"
    } else if l.contains("zeus") {
        "zeus"
    } else if l.contains("victory") {
        "trophy"
    } else if l.contains("steal") {
        "gem"
    } else if l.contains("achievement") || l.contains("challenge") {
        "medal"
    } else if l.contains("advancement") {
        "star"
    } else if l.contains("goal") {
        "flag"
    } else if l.contains("epic save") {
        "epic"
    } else if l.contains("save") {
        "save"
    } else if l.contains("hat trick") {
        "hat"
    } else if l.contains("assist") {
        "assist"
    } else if l.contains("demolition") {
        "demo"
    } else if l.contains("loud") {
        "loud"
    } else if l.contains("kill") {
        "kill"
    } else {
        "event"
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_mark_gets_its_icon_from_its_name() {
        assert_eq!(super::of("Headshot"), "headshot");
        assert_eq!(super::of("Kill"), "kill");
        assert_eq!(super::of("Knocked out"), "knock");
        assert_eq!(super::of("Arrested"), "arrest");
        assert_eq!(super::of("Penta kill"), "ace");
        assert_eq!(super::of("Ultra kill"), "multi");
        assert_eq!(super::of("Victory"), "trophy");
        assert_eq!(super::of("Epic save"), "epic");
        assert_eq!(super::of("Something new"), "event");
    }
}
