use crate::{
    Result,
    gr2::{Field, Member, Reader},
    require,
};
#[derive(Clone, Debug)]
pub struct Transform {
    pub flags: u32,
    pub translation: [f32; 3],
    pub rotation: [f32; 4],
    pub scale: [f32; 9],
}
#[derive(Clone, Debug)]
pub struct Bone {
    pub name: String,
    pub parent: i32,
    pub local: Transform,
    pub inverse: [f32; 16],
}
#[derive(Clone, Debug)]
pub struct Skeleton {
    pub name: String,
    pub bones: Vec<Bone>,
}
pub fn read_transform(r: &mut Reader, f: Field) -> Result<Transform> {
    require(f.member.kind == 9, "Expected original GR2 transform")?;
    let flags = r.int(f.data)?;
    require(flags & !7 == 0, "Unsupported transform flags")?;
    let scalar = Field {
        member: Member {
            kind: 10,
            array: 16,
            ..Default::default()
        },
        data: f.data.add(4)?,
    };
    let mut t = Transform {
        flags,
        translation: [0.; 3],
        rotation: [0.; 4],
        scale: [0.; 9],
    };
    for i in 0..16 {
        let v = r.number(scalar.clone(), i)?;
        match i {
            0..=2 => t.translation[i as usize] = v,
            3..=6 => t.rotation[i as usize - 3] = v,
            _ => t.scale[i as usize - 7] = v,
        }
    }
    Ok(t)
}
pub fn read_skeleton(r: &mut Reader) -> Result<Skeleton> {
    let field = r.find(r.root(), "Skeletons")?;
    let all = r.array(field)?;
    require(all.len() == 1, "Expected exactly one source skeleton")?;
    read_skeleton_node(r, all[0])
}

pub(crate) fn read_skeleton_node(r: &mut Reader, node: crate::gr2::Node) -> Result<Skeleton> {
    let field = r.find(node, "Name")?;
    let name = r.string(field)?;
    let field = r.find(node, "Bones")?;
    let nodes = r.array(field)?;
    let mut out = Skeleton {
        name,
        bones: vec![],
    };
    let mut names = std::collections::BTreeSet::new();
    for node in nodes {
        let field = r.find(node, "Name")?;
        let name = r.string(field)?;
        require(
            !name.is_empty() && names.insert(name.clone()),
            "Duplicate/empty bone name",
        )?;
        let field = r.find(node, "ParentIndex")?;
        let value = r.number(field, 0)?;
        require(
            value >= -1. && value < out.bones.len() as f32 && value == value.floor(),
            "Skeleton is not parent-first",
        )?;
        let field = r.find(node, "Transform")?;
        let local = read_transform(r, field)?;
        let field = r.find(node, "InverseWorldTransform")?;
        require(field.member.array == 16, "Invalid inverse bind matrix")?;
        let mut inverse = [0.; 16];
        for (i, v) in inverse.iter_mut().enumerate() {
            *v = r.number(field.clone(), i as u32)?;
        }
        out.bones.push(Bone {
            name,
            parent: value as i32,
            local,
            inverse,
        });
    }
    require(!out.bones.is_empty(), "Empty source skeleton")?;
    Ok(out)
}
