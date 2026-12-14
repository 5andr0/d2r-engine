//! Markdown and JSON forms of the listing (the user's first deliverable) and the one-line status of a skill
//! (the skill-test mode's status line).
use crate::chain::{basic_missile_func, FuncRef, Kind, Listing, SkillChain};
use std::collections::BTreeMap;
use std::fmt::Write;

fn func_text(f: &FuncRef) -> String {
    let name = f.name.as_deref().unwrap_or("name unknown");
    format!("{} {} ({name})", f.column, f.number)
}

/// What the generic path draws for the skill today, and what it leaves out (one line, also the viewer status).
pub fn status_line(s: &SkillChain) -> String {
    if s.passive {
        return "passive: nothing to cast".to_owned();
    }
    let mut parts = Vec::new();
    match s.anim.as_ref().and_then(|a| a.test_clip.as_ref().map(|c| (a, c))) {
        Some((a, c)) => parts.push(format!("anim {} {}", a.state.as_deref().unwrap_or("?"), c)),
        None if s.anim.as_ref().is_some_and(|a| a.mode.is_empty()) => parts.push("no anim (anim empty)".to_owned()),
        None => parts.push("anim MISSING".to_owned()),
    }
    let progs: usize = s.missiles.iter().map(|m| m.programs.len()).sum();
    let present: usize = s.missiles.iter().map(|m| m.programs.iter().filter(|p| p.file.present).count()).sum();
    if !s.missiles.is_empty() {
        parts.push(format!("missiles {} (programs {present}/{progs})", s.missiles.len()));
    }
    let ov = s.overlays.iter().filter(|o| o.definition.as_ref().is_some_and(|d| d.present)).count();
    if !s.overlays.is_empty() {
        parts.push(format!("overlays {ov}/{}", s.overlays.len()));
    }
    if !s.states.is_empty() {
        parts.push(format!("states {}", s.states.len()));
    }
    let snd = s.sounds.iter().filter(|x| x.file.as_ref().is_some_and(|f| f.present)).count();
    if !s.sounds.is_empty() {
        parts.push(format!("sounds {snd}/{}", s.sounds.len()));
    }
    let mut line = parts.join(", ");
    let _ = write!(line, "; {}", s.kind.label());
    if s.engine_port {
        line.push_str("; engine port (own path)");
    }
    if !s.missing.is_empty() {
        let _ = write!(line, "; missing {}", s.missing.len());
    }
    line
}

fn cell(s: &str) -> String {
    s.replace('|', "\\|").replace('\n', " ")
}

/// Markdown listing: summary per class, custom-work candidates, shared function families, then one table per class.
pub fn markdown(l: &Listing, source: &str) -> String {
    let mut o = String::new();
    let _ = writeln!(o, "# Classes and skills: generic chain listing (classes)\n");
    let _ = writeln!(o, "Read at run time from {source}. Nothing here is typed in: every class comes from playerclass.txt, every skill from skills.txt `charclass`.");
    let _ = writeln!(o, "Kinds: **data only** = no skill function (default missile creation or none), **shared functions** = every original function it names is used by 2+ class skills (one generic handler per function covers it), **single-skill function** = it names a function no other class skill uses (custom work unless an engine port exists), **passive** = nothing cast.");
    let _ = writeln!(o, "Function names: public legacy code reconstruction (D2MOO, classic game; D2R parity HYPOTHESIS); client columns have no public name (\"name unknown\").\n");
    if let Some(e) = &l.sounds_err {
        let _ = writeln!(o, "Sound bank not loaded ({e}): sound links read unknown.\n");
    }
    let _ = writeln!(o, "## Summary\n\n| Class | Code | Model | Skills | Passive | Data only | Shared functions | Single-skill function | Engine ports | Skills with a missing link |\n|---|---|---|---|---|---|---|---|---|---|");
    for c in &l.classes {
        let k = |kind: Kind| c.skills.iter().filter(|s| s.kind == kind).count();
        let model = if c.missing.is_empty() { format!("ok ({} parts, {} families)", c.models.1, c.families.len()) } else { c.missing.join("; ") };
        let _ = writeln!(
            o,
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
            c.name,
            c.code,
            cell(&model),
            c.skills.len(),
            k(Kind::Passive),
            k(Kind::DataOnly),
            k(Kind::SharedFunctions),
            k(Kind::SingleSkillFunction),
            c.skills.iter().filter(|s| s.engine_port).count(),
            c.skills.iter().filter(|s| !s.passive && !s.missing.is_empty()).count()
        );
    }

    let _ = writeln!(o, "\n## Custom-work candidates (single-skill function, no engine port)\n\n| Class | Id | Skill | Function used by this skill only |\n|---|---|---|---|");
    for c in &l.classes {
        for s in c.skills.iter().filter(|s| s.kind == Kind::SingleSkillFunction && !s.engine_port) {
            let mut only: Vec<String> = s.functions.iter().filter(|f| f.class_skills_sharing.len() < 2).map(func_text).collect();
            only.extend(s.missiles.iter().flat_map(|m| m.functions.iter().filter(|f| !basic_missile_func(f) && f.rows_sharing < 2).map(move |f| format!("{} {}", m.name, func_text(f)))));
            let _ = writeln!(o, "| {} | {} | {} | {} |", c.name, s.id, cell(s.display.as_deref().unwrap_or(&s.skill)), cell(&only.join("; ")));
        }
    }

    let mut fam: BTreeMap<(String, i32), (Option<String>, Vec<String>)> = BTreeMap::new();
    for c in &l.classes {
        for s in &c.skills {
            for f in &s.functions {
                if f.class_skills_sharing.len() >= 2 {
                    fam.entry((f.column.clone(), f.number)).or_insert_with(|| (f.name.clone(), f.class_skills_sharing.clone()));
                }
            }
        }
    }
    let mut fams: Vec<_> = fam.into_iter().collect();
    fams.sort_by(|a, b| b.1 .1.len().cmp(&a.1 .1.len()).then(a.0.cmp(&b.0)));
    let _ = writeln!(o, "\n## Shared function families (one generic handler each)\n\n| Column | Number | Public name | Class skills | Skills |\n|---|---|---|---|---|");
    for ((col, n), (name, skills)) in &fams {
        let _ = writeln!(o, "| {col} | {n} | {} | {} | {} |", name.as_deref().unwrap_or("unknown"), skills.len(), cell(&skills.join(", ")));
    }

    for c in &l.classes {
        let _ = writeln!(o, "\n## {} ({})\n", c.name, c.code);
        let _ = writeln!(
            o,
            "Entity `{}` {}; state machine {}; skeleton {}; part models {}/{}; animations {}/{}; weapon families {}.\n",
            c.entity.path,
            if c.entity.present { "present" } else { "MISSING" },
            c.state_machine.as_ref().map_or("unknown".to_owned(), |f| format!("`{}` {}", f.path, if f.present { "present" } else { "MISSING" })),
            c.skeleton.as_ref().map_or("unknown".to_owned(), |f| if f.present { "present".to_owned() } else { "MISSING".to_owned() }),
            c.models.1,
            c.models.0,
            c.animations.1,
            c.animations.0,
            c.families.join(" ")
        );
        let _ = writeln!(o, "| Id | Skill | Kind | Animation (state, test clip, release) | Missiles -> programs | Overlays / states | Sounds | Original functions | Missing |\n|---|---|---|---|---|---|---|---|---|");
        for s in &c.skills {
            let anim = match &s.anim {
                None => "unknown".to_owned(),
                Some(a) => format!(
                    "{} -> {}{}{} {}{}",
                    if a.mode.is_empty() { "-" } else { &a.mode },
                    a.state.as_deref().unwrap_or("NO STATE"),
                    if a.own_state { " (own)" } else { "" },
                    if a.steps > 1 { format!(", {} steps", a.steps) } else { String::new() },
                    a.test_clip.as_deref().unwrap_or("NO CLIP"),
                    a.release.as_ref().map_or(String::new(), |r| format!(" @{:.3}s {}", r.seconds, r.bone))
                ) + &{
                    let absent: Vec<&str> = a.clips.iter().filter(|c| c.file.as_ref().is_some_and(|f| !f.present)).map(|c| c.family.as_str()).collect();
                    if absent.is_empty() { String::new() } else { format!("; families without a clip in the bundle: {}", absent.join(" ")) }
                },
            };
            let mis: Vec<String> = s
                .missiles
                .iter()
                .map(|m| {
                    let progs: Vec<String> = m.programs.iter().map(|p| format!("{}{}", p.file.path.rsplit('/').next().unwrap_or(""), if p.file.present { "" } else { " (MISSING)" })).collect();
                    let ent = match &m.entity {
                        None => "no HD entity".to_owned(),
                        Some(e) if !e.present => "entity MISSING".to_owned(),
                        Some(_) if progs.is_empty() => "no program".to_owned(),
                        Some(_) => progs.join(" + "),
                    };
                    format!("{}{} -> {}", "·".repeat(m.depth), m.name, ent)
                })
                .collect();
            let mut ov: Vec<String> = s.overlays.iter().map(|x| format!("{} {}{}", x.column, x.name, if x.definition.as_ref().is_some_and(|d| d.present) { "" } else { " (MISSING)" })).collect();
            ov.extend(s.states.iter().map(|x| format!("{} {} ({} overlays)", x.column, x.name, x.overlays.len())));
            let snd: Vec<String> = s.sounds.iter().map(|x| format!("{} {}{}", x.column, x.name, if x.file.as_ref().is_some_and(|f| f.present) { "" } else if x.row_found.is_none() { " (unknown)" } else { " (MISSING)" })).collect();
            let mut fun: Vec<String> = s.functions.iter().map(|f| format!("{} [{} class skills]", func_text(f), f.class_skills_sharing.len())).collect();
            for m in &s.missiles {
                for f in m.functions.iter().filter(|f| !basic_missile_func(f)) {
                    fun.push(format!("{} {} [{} missiles]", m.name, func_text(f), f.rows_sharing));
                }
            }
            let kind = format!("{}{}", s.kind.label(), if s.engine_port { ", engine port" } else { "" });
            let _ = writeln!(
                o,
                "| {} | {} | {} | {} | {} | {} | {} | {} | {} |",
                s.id,
                cell(s.display.as_deref().unwrap_or(&s.skill)),
                kind,
                cell(&anim),
                cell(&mis.join("<br>")),
                cell(&ov.join("<br>")),
                cell(&snd.join("<br>")),
                cell(&fun.join("<br>")),
                cell(&s.missing.join("<br>"))
            );
        }
    }
    o
}

pub fn json(l: &Listing) -> String {
    serde_json::to_string_pretty(l).unwrap_or_default()
}
