//! Per-game recipes gathered from community repos: launch options, JVM flags and links.
//! Pitcrew doesn't change game files or launchers itself. It shows the text with its source, and you paste it in.
use serde_json::Value;

pub struct Item { pub label: String, pub where_: String, pub text: String, pub note: String, pub evidence: String, pub source: (String, String) }
pub struct Recipe { pub game: String, pub intro: String, pub items: Vec<Item>, pub links: Vec<(String, String)> }

const JSON: &str = include_str!("../assets/game_recipes.json");

fn s(v: &Value, k: &str) -> String { v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string() }
fn pair(v: Option<&Value>) -> (String, String) {
    let a = v.and_then(|x| x.as_array());
    (a.and_then(|a| a.first()).and_then(|x| x.as_str()).unwrap_or("").to_string(), a.and_then(|a| a.get(1)).and_then(|x| x.as_str()).unwrap_or("").to_string())
}

/// Recipes whose keywords appear in the game's name or program path.
pub fn for_game(name: &str, path: &str) -> Vec<Recipe> {
    let hay = format!("{} {}", name, path).to_lowercase();
    let all: Vec<Value> = serde_json::from_str(JSON).unwrap_or_default();
    all.iter().filter(|r| r.get("match").and_then(|m| m.as_array()).map_or(false, |m| m.iter().filter_map(|x| x.as_str()).any(|k| hay.contains(k)))).map(|r| Recipe {
        game: s(r, "game"), intro: s(r, "intro"),
        items: r.get("items").and_then(|i| i.as_array()).map(|a| a.iter().map(|i| Item { label: s(i, "label"), where_: s(i, "where"), text: s(i, "text"), note: s(i, "note"), evidence: s(i, "evidence"), source: pair(i.get("source")) }).collect()).unwrap_or_default(),
        links: r.get("links").and_then(|l| l.as_array()).map(|a| a.iter().map(|l| pair(Some(l))).collect()).unwrap_or_default(),
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_recipes_parse_and_have_sources() {
        let all: Vec<Value> = serde_json::from_str(JSON).expect("valid json");
        assert!(all.len() >= 4);
        for r in &all { assert!(!s(r, "game").is_empty() && r.get("match").is_some()); }
        for g in ["Minecraft", "Counter-Strike 2", "Apex Legends", "Dota 2", "MapleStory"] { assert!(!for_game(g, "").is_empty(), "{g}"); }
        for rec in for_game("Minecraft", "") { for i in &rec.items { assert!(i.text.starts_with("-XX") && i.source.1.starts_with("https://")); } }
    }
    #[test]
    fn minecraft_flags_are_safe_to_paste() {
        let r = for_game("Minecraft Launcher", r"C:\Program Files\Java\bin\javaw.exe");
        let t = &r[0].items[0].text;
        assert!(!t.contains("UseLargePages"), "large pages needs a security privilege");
        assert!(!t.contains("-Xmx") && !t.contains("-Xms"), "memory is the user's call");
        assert!(for_game("Notepad", r"C:\Windows\notepad.exe").is_empty());
    }
}
