//! Report widget and event-field coverage without copying layout contents.

use std::collections::BTreeMap;
use std::path::Path;
use std::{env, fs};

use d2r_ui::{jsonc, layout::WidgetNode};
use serde::Serialize;

#[derive(Default, Serialize)]
struct LayoutAudit {
    widgets: BTreeMap<String, usize>,
    message_fields: BTreeMap<String, usize>,
    structural_errors: BTreeMap<String, usize>,
}

impl LayoutAudit {
    fn visit(&mut self, node: Result<WidgetNode<'_>, &'static str>) {
        let node = match node {
            Ok(node) => node,
            Err(error) => {
                *self.structural_errors.entry(error.to_owned()).or_default() += 1;
                return;
            }
        };
        *self.widgets.entry(node.kind().to_owned()).or_default() += 1;
        if let Some(fields) = node.fields().and_then(serde_json::Value::as_object) {
            for key in fields
                .keys()
                .filter(|key| key.ends_with("Message") || key.ends_with("Messages"))
            {
                *self.message_fields.entry(key.clone()).or_default() += 1;
            }
        }
        for child in node.children() {
            self.visit(child);
        }
    }
}

fn add_report(
    name: String,
    text: &str,
    reports: &mut BTreeMap<String, LayoutAudit>,
    errors: &mut BTreeMap<String, String>,
) {
    match jsonc::parse(text) {
        Ok(layout) => {
            let mut report = LayoutAudit::default();
            report.visit(WidgetNode::from_value(&layout));
            reports.insert(name, report);
        }
        Err(error) => {
            errors.insert(name, error);
        }
    }
}

fn is_layout(name: &str) -> bool {
    name.ends_with(".json") && !name.rsplit('/').next().unwrap_or(name).starts_with('_')
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args_os().skip(1);
    let source = args
        .next()
        .ok_or("usage: ui-layout-audit LAYOUT_DIRECTORY | --installed [FILTER]")?;
    let filter = args
        .next()
        .map(|value| value.to_string_lossy().to_lowercase());
    if args.next().is_some() || (source != "--installed" && filter.is_some()) {
        return Err("usage: ui-layout-audit LAYOUT_DIRECTORY | --installed [FILTER]".into());
    }
    let mut reports = BTreeMap::new();
    let mut errors = BTreeMap::new();
    if source == "--installed" {
        const PREFIX: &str = "data/global/ui/layouts/";
        let mut casc = d2r_assets::casc::CascSource::locate().map_err(|error| error.0)?;
        let mut paths: Vec<_> = casc
            .list()
            .map_err(|error| error.0)?
            .into_iter()
            .map(|entry| entry.path)
            .filter(|name| {
                name.starts_with(PREFIX)
                    && is_layout(name)
                    && filter
                        .as_ref()
                        .is_none_or(|filter| name[PREFIX.len()..].contains(filter))
            })
            .collect();
        paths.sort_unstable();
        paths.dedup();
        for path in paths {
            let name = path[PREFIX.len()..].to_owned();
            match casc.read_raw(&path) {
                Ok(bytes) => add_report(
                    name,
                    &String::from_utf8_lossy(&bytes),
                    &mut reports,
                    &mut errors,
                ),
                Err(error) => {
                    errors.insert(name, error.0);
                }
            }
        }
    } else {
        for entry in fs::read_dir(Path::new(&source))? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if entry.file_type()?.is_file() && is_layout(&name) {
                add_report(
                    name,
                    &fs::read_to_string(entry.path())?,
                    &mut reports,
                    &mut errors,
                );
            }
        }
    }
    let report = serde_json::json!({ "layouts": reports, "errors": errors });
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}
