use crate::{Binding, Led, Mapping, Mode, Trigger};
use anyhow::{Context, Result};
use roxmltree::Node;

/// Converts the XML part of a Mixxx controller mapping (GPL-2.0-or-later). Returns the
/// mapping and the names of controls that could not be converted: mostly those that
/// call the mapping's JavaScript.
pub fn import_mixxx(xml: &str) -> Result<(Mapping, Vec<String>)> {
    let doc = roxmltree::Document::parse(xml).context("this is not a Mixxx mapping file")?;
    let root = doc.root_element();
    let find = |n: Node, tag: &str| -> Option<String> {
        n.descendants().find(|c| c.has_tag_name(tag)).and_then(|c| c.text()).map(|t| t.trim().to_string())
    };
    let controller = root.descendants().find(|n| n.has_tag_name("controller")).context("the file has no controller section")?;
    let name = find(root, "name").unwrap_or_else(|| "Mixxx mapping".into());
    let port = controller.attribute("id").unwrap_or(&name).to_string();
    let mut m = Mapping { name, port, ..Default::default() };
    let mut skipped = Vec::new();
    for c in controller.descendants().filter(|n| n.has_tag_name("control")) {
        let (Some(group), Some(key)) = (find(c, "group"), find(c, "key")) else { continue };
        let options: Vec<String> = c
            .descendants()
            .find(|n| n.has_tag_name("options"))
            .map(|o| o.children().filter(|n| n.is_element()).map(|n| n.tag_name().name().to_lowercase()).collect())
            .unwrap_or_default();
        let has = |o: &str| options.iter().any(|x| x == o);
        let on = find(c, "status").zip(find(c, "midino")).and_then(|(s, n)| trigger(&s, &n));
        match (has("script-binding"), on, action(&group, &key)) {
            (false, Some(on), Some((action, continuous))) => {
                // A note-off line repeats its note-on line here.
                if m.bindings.iter().any(|b| b.on == on && b.action == action) {
                    continue;
                }
                m.bindings.push(Binding {
                    on,
                    mode: match () {
                        _ if has("selectknob") || has("diff") => Mode::Relative,
                        _ if has("rot64") || has("spread64") => Mode::Relative64,
                        _ if continuous => Mode::Absolute,
                        _ => Mode::Button,
                    },
                    // Mixxx's pitch fader grows downwards, ours upwards.
                    invert: has("invert") != (key == "rate"),
                    soft_takeover: has("soft-takeover"),
                    action,
                    lsb: None,
                    shift: false,
                    scale: None,
                });
            }
            _ => skipped.push(format!("{group} {key}")),
        }
    }
    for o in controller.descendants().filter(|n| n.has_tag_name("output")) {
        let (Some(group), Some(key)) = (find(o, "group"), find(o, "key")) else { continue };
        let to = find(o, "status").zip(find(o, "midino")).and_then(|(s, n)| trigger(&s, &n));
        if let (Some(to), Some((action, _))) = (to, action(&group, &key.replace("_indicator", "").replace("_enabled", "_activate"))) {
            let byte = |tag: &str, d: u8| find(o, tag).and_then(|v| number(&v)).unwrap_or(d);
            m.leds.push(Led { action, to, on: byte("on", 127), off: byte("off", 0) });
        }
    }
    skipped.sort();
    skipped.dedup();
    Ok((m, skipped))
}

fn number(s: &str) -> Option<u8> {
    match s.strip_prefix("0x").or(s.strip_prefix("0X")) {
        Some(h) => u8::from_str_radix(h, 16).ok(),
        None => s.parse().ok(),
    }
}

fn trigger(status: &str, no: &str) -> Option<Trigger> {
    let (s, n) = (number(status)?, number(no)?);
    let ch = s & 0x0f;
    match s & 0xf0 {
        0x80 | 0x90 => Some(Trigger::Note(ch, n)),
        0xb0 => Some(Trigger::Cc(ch, n)),
        0xe0 => Some(Trigger::Pitch(ch)),
        _ => None,
    }
}

/// Our name for a Mixxx control, and whether it is a knob or fader.
fn action(group: &str, key: &str) -> Option<(String, bool)> {
    if group == "[Master]" {
        return Some(match key {
            "crossfader" => ("mixer.crossfader".into(), true),
            "gain" | "volume" => ("mixer.master".into(), true),
            "headMix" => ("mixer.cuemix".into(), true),
            "headGain" | "headVolume" => ("mixer.cuelevel".into(), true),
            _ => return None,
        });
    }
    let inner = group.trim_start_matches('[').trim_end_matches(']');
    let deck = |prefix: &str| -> Option<u8> {
        let i = inner.find(prefix)? + prefix.len();
        inner[i..].chars().take_while(char::is_ascii_digit).collect::<String>().parse().ok().filter(|d| (1..=4).contains(d))
    };
    let d = deck("[Channel").or_else(|| deck("Channel"))?;
    if inner.starts_with("EqualizerRack") {
        let band = match key {
            "parameter1" => "low",
            "parameter2" => "mid",
            "parameter3" => "high",
            _ => return None,
        };
        return Some((format!("deck{d}.eq.{band}"), true));
    }
    if inner.starts_with("QuickEffectRack") {
        return (key == "super1").then(|| (format!("deck{d}.filter"), true));
    }
    let number = |prefix: &str, suffix: &str| key.strip_prefix(prefix)?.strip_suffix(suffix)?.parse::<f64>().ok();
    let (name, continuous) = match key {
        "play" => ("play".to_string(), false),
        "cue_default" => ("cue".into(), false),
        "beatsync" | "sync_enabled" | "sync_activate" => ("sync".into(), false),
        "sync_leader" | "sync_master" => ("leader".into(), false),
        "pfl" => ("pfl".into(), false),
        "keylock" => ("keylock".into(), false),
        "quantize" => ("quantise".into(), false),
        "loop_in" => ("loop.in".into(), false),
        "loop_out" => ("loop.out".into(), false),
        "reloop_toggle" | "reloop_exit" => ("loop.toggle".into(), false),
        "loop_halve" => ("loop.halve".into(), false),
        "loop_double" => ("loop.double".into(), false),
        "rate_temp_up" => ("nudge.up".into(), false),
        "rate_temp_down" => ("nudge.down".into(), false),
        "volume" => ("fader".into(), true),
        "pregain" => ("trim".into(), true),
        "rate" => ("pitch".into(), true),
        "filterLow" => ("eq.low".into(), true),
        "filterMid" => ("eq.mid".into(), true),
        "filterHigh" => ("eq.high".into(), true),
        "jog" => ("jog".into(), true),
        _ => {
            if let Some(n) = number("hotcue_", "_activate").or_else(|| number("hotcue_", "_set")) {
                (format!("hotcue.{n}"), false)
            } else if let Some(n) = number("hotcue_", "_clear") {
                (format!("hotcue.{n}.clear"), false)
            } else if let Some(n) = number("beatloop_", "_toggle").or_else(|| number("beatloop_", "_activate")) {
                (format!("loop.beats.{n}"), false)
            } else if let Some(n) = number("beatjump_", "_forward") {
                (format!("jump.beats.{n}"), false)
            } else {
                let n = number("beatjump_", "_backward")?;
                (format!("jump.beats.-{n}"), false)
            }
        }
    };
    Some((format!("deck{d}.{name}"), continuous))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_plain_controls_and_reports_scripts() {
        let xml = r#"<?xml version='1.0'?><MixxxMIDIPreset><info><name>Test Deck</name></info><controller id="Test">
          <controls>
            <control><group>[Channel1]</group><key>play</key><status>0x90</status><midino>0x0B</midino><options><normal/></options></control>
            <control><group>[Channel1]</group><key>play</key><status>0x80</status><midino>0x0B</midino><options><normal/></options></control>
            <control><group>[Channel2]</group><key>rate</key><status>0xB1</status><midino>0x00</midino><options><soft-takeover/></options></control>
            <control><group>[EqualizerRack1_[Channel2]_Effect1]</group><key>parameter3</key><status>0xB1</status><midino>7</midino></control>
            <control><group>[Channel4]</group><key>pfl</key><status>0x93</status><midino>0x0C</midino></control>
            <control><group>[Channel1]</group><key>beatloop_7_toggle</key><status>0x97</status><midino>0x01</midino></control>
            <control><group>[Channel1]</group><key>Test.wheel</key><status>0xB0</status><midino>0x22</midino><options><script-binding/></options></control>
          </controls>
          <outputs><output><group>[Channel1]</group><key>play_indicator</key><status>0x90</status><midino>0x0B</midino><on>0x7F</on></output></outputs>
        </controller></MixxxMIDIPreset>"#;
        let (m, skipped) = import_mixxx(xml).unwrap();
        let got: Vec<_> = m.bindings.iter().map(|b| (b.action.as_str(), b.on, b.mode, b.invert)).collect();
        assert_eq!(got, [
            ("deck1.play", Trigger::Note(0, 11), Mode::Button, false),
            ("deck2.pitch", Trigger::Cc(1, 0), Mode::Absolute, true),
            ("deck2.eq.high", Trigger::Cc(1, 7), Mode::Absolute, false),
            ("deck4.pfl", Trigger::Note(3, 12), Mode::Button, false),
            ("deck1.loop.beats.7", Trigger::Note(7, 1), Mode::Button, false),
        ]);
        assert_eq!(m.leds.len(), 1);
        assert_eq!(skipped, ["[Channel1] Test.wheel"]);
    }
}
