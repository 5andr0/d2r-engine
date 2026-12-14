//! Structured access to a parsed widget tree for authored layouts and format inspection.

use serde_json::Value;

use crate::jsonc::Profile;

#[derive(Clone, Copy, Debug)]
pub struct WidgetNode<'a> {
    value: &'a Value,
    kind: &'a str,
}

impl<'a> WidgetNode<'a> {
    pub fn from_value(value: &'a Value) -> Result<Self, &'static str> {
        let kind = value
            .get("type")
            .and_then(Value::as_str)
            .ok_or("missing widget type")?;
        if value
            .get("children")
            .is_some_and(|children| !children.is_array())
        {
            return Err("widget children must be an array");
        }
        Ok(Self { value, kind })
    }

    pub fn kind(self) -> &'a str {
        self.kind
    }

    pub fn name(self) -> Option<&'a str> {
        self.value.get("name").and_then(Value::as_str)
    }

    pub fn fields(self) -> Option<&'a Value> {
        self.value.get("fields")
    }

    pub fn resolved_fields(self, profile: &Profile) -> Option<Value> {
        self.fields().map(|fields| profile.resolve(fields))
    }

    pub fn children(self) -> impl Iterator<Item = Result<Self, &'static str>> + 'a {
        self.value
            .get("children")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(Self::from_value)
    }

    /// Resolve names one level at a time. The path starts below this node.
    pub fn at_path(mut self, path: &[&str]) -> Result<Option<Self>, &'static str> {
        for name in path {
            let mut found = None;
            for child in self.children() {
                let child = child?;
                if child.name() == Some(name) && found.replace(child).is_some() {
                    return Err("widget name is ambiguous among siblings");
                }
            }
            let Some(child) = found else { return Ok(None) };
            self = child;
        }
        Ok(Some(self))
    }
}

#[cfg(test)]
mod tests {
    use super::WidgetNode;
    use crate::jsonc::{Profile, parse};
    use serde_json::json;

    #[test]
    fn paths_disambiguate_reused_names_and_resolve_fields() {
        let document = parse(
            r#"{
            "type": "Panel",
            "children": [
                {"type": "Group", "name": "Content", "children": [
                    {"type": "Label", "name": "Title", "fields": "$Heading",
                     "fields": {"text": "@Title"}}
                ]},
                {"type": "Group", "name": "Sidebar", "children": [
                    {"type": "Label", "name": "Title"}
                ]}
            ]
        }"#,
        )
        .unwrap();
        let root = WidgetNode::from_value(&document).unwrap();
        let title = root.at_path(&["Content", "Title"]).unwrap().unwrap();
        let profile = Profile::from_value(json!({"Heading": {"size": 18}}));
        assert_eq!(title.kind(), "Label");
        assert_eq!(
            title.resolved_fields(&profile),
            Some(json!({"size": 18, "text": "@Title"}))
        );
        assert!(
            root.at_path(&["Sidebar", "Title"])
                .unwrap()
                .unwrap()
                .fields()
                .is_none()
        );
        assert!(root.at_path(&["Title"]).unwrap().is_none());
    }

    #[test]
    fn rejects_invalid_children_and_ambiguous_siblings() {
        let malformed = json!({"type": "Panel", "children": {}});
        assert!(WidgetNode::from_value(&malformed).is_err());
        let tree = json!({"type": "Panel", "children": [
            {"type": "Label", "name": "Duplicate"},
            {"type": "Button", "name": "Duplicate"}
        ]});
        assert!(
            WidgetNode::from_value(&tree)
                .unwrap()
                .at_path(&["Duplicate"])
                .is_err()
        );
    }
}
