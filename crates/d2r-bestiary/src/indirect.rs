//! Installed skill links. A link describes the table declaration; the game's
//! handler decides whether it executes, and can have effects outside the table.
use crate::page::{Line, Tone};
use crate::stats::element_name;
use crate::tables::Tables;
use crate::tsv::Tsv;
use std::collections::{BTreeSet, VecDeque};

pub(crate) fn append_effects(tables: &Tables, skill: &str, lines: &mut Vec<Line>) {
    let Some(row) = tables.skills.find("skill", skill) else { return };
    let first = lines.len();
    let skills = &tables.skills;
    modifiers(skills, row, "aurastat", "aurastatcalc", 6, lines);
    modifiers(skills, row, "passivestat", "passivecalc", 14, lines);
    let mut roots = Vec::new();
    for field in ["srvmissile", "srvmissilea", "srvmissileb", "srvmissilec"] {
        let name = skills.get(row, field);
        if !name.is_empty() && !roots.iter().any(|root: &(&str, String)| root.0.eq_ignore_ascii_case(name)) {
            roots.push((name, format!("skills.txt[{skill}].{field}")));
        }
    }
    let state_start = lines.len();
    for (field, role) in [("aurastate", "Caster state"), ("auratargetstate", "Target state"), ("passivestate", "Passive state")] {
        let name = skills.get(row, field);
        if name.is_empty() { continue; }
        let source = format!("skills.txt[{skill}].{field}");
        let Some(state) = tables.states.find("state", name) else {
            unknown(lines, &source, "state", name);
            continue;
        };
        let states = &tables.states;
        let kind = if states.get(state, "curse") == "1" { " (curse)" } else { "" };
        text(lines, format!("{role} {name}{kind} [{source}]"));
        let stat = states.get(state, "stat");
        if !stat.is_empty() {
            text(lines, format!("State stat {stat} [states.txt[{name}].stat]"));
        }
        let missile = states.get(state, "missile");
        if !missile.is_empty() {
            let source = format!("states.txt[{name}].missile");
            if let Some(link) = tables.missiles.find("Missile", missile) {
                text(lines, format!("State-linked missile {missile}{} [{source}]", element_suffix(&tables.missiles, link)));
                roots.push((missile, source));
            } else {
                unknown(lines, &source, "missile", missile);
            }
        }
        let linked = states.get(state, "skill");
        if !linked.is_empty() && !linked.eq_ignore_ascii_case(skill) {
            skill_link(tables, linked, &format!("states.txt[{name}].skill"), lines);
        }
        if stat.is_empty() && missile.is_empty() && linked.is_empty() && state_start == first {
            lines.push(Line::Text(format!("State modifiers are unknown for {name}."), Tone::Unknown));
        }
    }
    if lines.len() != state_start {
        let formula = skills.get(row, "auralencalc");
        if !formula.is_empty() {
            text(lines, format!("State duration formula {formula} [skills.txt[{skill}].auralencalc]"));
        }
    }
    append_missile_links(tables, skill, roots, lines);
}

fn modifiers(skills: &Tsv, row: usize, stat: &str, calc: &str, count: usize, lines: &mut Vec<Line>) {
    for index in 1..=count {
        let stat_field = format!("{stat}{index}");
        let name = skills.get(row, &stat_field);
        if name.is_empty() { continue; }
        let calc_field = format!("{calc}{index}");
        let formula = skills.get(row, &calc_field);
        let value = if formula.is_empty() { "value unknown".to_owned() } else { format!("formula {formula}") };
        text(lines, format!("Modifier {name}, {value} [skills.txt.{stat_field}/{calc_field}]"));
    }
}

fn append_missile_links(tables: &Tables, skill: &str, roots: Vec<(&str, String)>, lines: &mut Vec<Line>) {
    let missiles = &tables.missiles;
    let mut pending = VecDeque::new();
    for (name, source) in roots {
        match missiles.find("Missile", name) {
            Some(row) => pending.push_back(row),
            None => unknown(lines, &source, "missile", name),
        }
    }
    let mut seen = BTreeSet::new();
    while let Some(row) = pending.pop_front() {
        if !seen.insert(row) { continue; }
        let parent = missiles.get(row, "Missile");
        for field in ["SubMissile1", "SubMissile2", "SubMissile3", "HitSubMissile1", "HitSubMissile2", "HitSubMissile3", "HitSubMissile4"] {
            let child = missiles.get(row, field);
            if child.is_empty() { continue; }
            let source = format!("missiles.txt[{parent}].{field}");
            let Some(link) = missiles.find("Missile", child) else {
                unknown(lines, &source, "missile", child);
                continue;
            };
            let label = if field.starts_with("Hit") { "Hit-linked missile" } else { "Child missile" };
            text(lines, format!("{label} {child}{} [{source}]", element_suffix(missiles, link)));
            pending.push_back(link);
        }
        let impact = missiles.get(row, "ExplosionMissile");
        if !impact.is_empty() {
            let source = format!("missiles.txt[{parent}].ExplosionMissile");
            if missiles.find("Missile", impact).is_some() {
                text(lines, format!("Visual impact {impact} [{source}]"));
            } else {
                unknown(lines, &source, "visual impact", impact);
            }
        }
        let linked = missiles.get(row, "Skill");
        if !linked.is_empty() && !linked.eq_ignore_ascii_case(skill) {
            skill_link(tables, linked, &format!("missiles.txt[{parent}].Skill"), lines);
        }
        let frames = missiles.get(row, "ELen");
        if frames.parse::<u32>().is_ok_and(|frames| frames > 0) {
            text(lines, format!("{parent} base elemental duration {frames} frames [missiles.txt.ELen]"));
        }
    }
}

fn skill_link(tables: &Tables, name: &str, source: &str, lines: &mut Vec<Line>) {
    match tables.skills.find("skill", name) {
        Some(row) => text(lines, format!("Linked skill {name}{} [{source}]", element_suffix(&tables.skills, row))),
        None => unknown(lines, source, "skill", name),
    }
}

fn element_suffix(table: &Tsv, row: usize) -> String {
    let element = table.get(row, "EType");
    if element.is_empty() { String::new() } else { format!(" ({})", element_name(element)) }
}

fn text(lines: &mut Vec<Line>, text: String) { lines.push(Line::Text(text, Tone::Dim)); }

fn unknown(lines: &mut Vec<Line>, source: &str, kind: &str, name: &str) {
    lines.push(Line::Text(format!("Unknown {kind} {name} [{source}]"), Tone::Unknown));
}
