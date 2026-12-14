//! Original state 96 supplies a body color selector for the full lifetime of a Revive.
use crate::map_cold::{composed, state_colour, transform_block};
use d2r_game::skills::Tsv;

pub(crate) const SHIFT: u32 = 73;

pub(crate) fn load(states: &str, transforms: &[u8]) -> Result<Vec<u8>, String> {
    let table = Tsv::parse(states.as_bytes());
    let state = table.rows.iter().find(|r| table.get(r,"state") == "revive")
        .ok_or("states.txt: missing revive")?;
    if table.get(state,"*ID") != "96" || table.get(state,"setfunc") != "15"
        || table.get(state,"monstaydeath") != "1"
        || state_colour(states,"revive")? != Some((85,SHIFT))
    {
        return Err("unresolved revive state color or death persistence".into());
    }
    let (block, _) = transform_block(transforms, SHIFT)?;
    composed(&block)
}

/// Freeze, cold and poison all have higher installed color priority than Revive.
pub(crate) fn select(higher_priority: Option<u32>, revived: bool) -> Option<u32> {
    higher_priority.or_else(|| revived.then_some(SHIFT))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revive_material_keeps_higher_priority_states_and_exact_authored_block() {
        let states = "state\t*ID\tsetfunc\tmonstaydeath\tcolorpri\tcolorshift\nrevive\t96\t15\t1\t85\t73\n";
        let zero=serde_json::json!({"x":0.,"y":0.,"z":0.,"w":0.});
        let row=serde_json::json!({"name":"ColorTransform_072","colorAdjustment":{"x":0.0,"y":-1.0,"z":-0.64,"w":1.0},
            "hueAdjustment0":zero,"hueAdjustment1":zero,"satAdjustment0":zero,"satAdjustment1":zero,
            "colorTint":{"x":0.0,"y":0.0,"z":0.0,"w":0.1137255}});
        let mut rows=vec![serde_json::Value::Null;72];
        rows.push(row);
        let transforms=serde_json::to_vec(&serde_json::json!({"transforms":rows})).unwrap();
        let actual=load(states,&transforms).unwrap();
        assert_eq!(actual.len(),288);
        assert_eq!(f32::from_le_bytes(actual[4..8].try_into().unwrap()),-1.);
        assert_eq!(&actual[0..96],&actual[192..288]);
        assert!(load(&states.replace("15\t1","15\t0"),&transforms).is_err());
        assert_eq!(select(None,true),Some(73));
        assert_eq!(select(Some(108),true),Some(108));
        assert_eq!(select(Some(104),true),Some(104));
        assert_eq!(select(None,false),None);
    }
}
