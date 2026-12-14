use crate::{Result, require};
use glam::{Mat3, Mat4, Quat, Vec3};
use sha2::{Digest, Sha256};
pub type Matrix = [f32; 16];
#[derive(Clone, Debug)]
pub struct Joint {
    pub parent: i32,
    pub inverse_bind: Matrix,
}
#[derive(Clone, Debug)]
pub struct AffinePose {
    pub(crate) stretch: Mat3,
    pub(crate) rotation: Quat,
    pub(crate) translation: Vec3,
}
pub(crate) fn matrix(value: &Matrix) -> Result<Mat4> {
    require(value.iter().all(|x| x.is_finite()), "nonfinite matrix")?;
    require(
        value[3].abs() < 1e-5
            && value[7].abs() < 1e-5
            && value[11].abs() < 1e-5
            && (value[15] - 1.).abs() < 1e-5,
        "non-affine matrix",
    )?;
    Ok(Mat4::from_cols_array(value)) // Storage-identical transpose of row-vector source.
}
pub(crate) fn inverse(value: Mat4) -> Result<Mat4> {
    require(
        value.determinant().is_finite() && value.determinant().abs() > 1e-12,
        "singular matrix",
    )?;
    let result = value.inverse();
    require(result.is_finite(), "nonfinite inverse matrix")?;
    Ok(result)
}
impl AffinePose {
    pub fn from_row_matrix(source: &Matrix) -> Result<Self> {
        let m = matrix(source)?;
        let linear = Mat3::from_mat4(m);
        let mut rotation = linear;
        for _ in 0..20 {
            require(
                rotation.determinant().is_finite() && rotation.determinant().abs() > 1e-12,
                "singular affine decomposition",
            )?;
            rotation = (rotation + rotation.inverse().transpose()) * 0.5;
        }
        require(
            rotation.determinant() > 0.,
            "reflected local transform is unsupported by accepted profile",
        )?;
        let result = Self {
            stretch: rotation.transpose() * linear,
            rotation: Quat::from_mat3(&rotation).normalize(),
            translation: m.w_axis.truncate(),
        };
        let restored = result.to_row_matrix();
        require(
            source
                .iter()
                .zip(restored)
                .all(|(a, b)| (a - b).abs() <= 0.002),
            "full affine roundtrip differs",
        )?;
        Ok(result)
    }
    pub fn to_row_matrix(&self) -> Matrix {
        let mut m = Mat4::from_mat3(Mat3::from_quat(self.rotation) * self.stretch);
        m.w_axis = self.translation.extend(1.);
        m.to_cols_array()
    }
    /// Public so the viewer's run + cast layer mixes with the approved arithmetic.
    pub fn mix(&self, other: &Self, weight: f32) -> Self {
        Self {
            stretch: self.stretch + (other.stretch - self.stretch) * weight,
            rotation: self.rotation.slerp(other.rotation, weight),
            translation: self.translation + (other.translation - self.translation) * weight,
        }
    }
}
#[derive(Clone, Debug)]
pub struct BlendedPose {
    pub local: Vec<Matrix>,
    pub world: Vec<Matrix>,
    pub skin: Vec<Matrix>,
    pub lower_global_max_error: f32,
}
#[derive(Clone, Debug)]
pub struct MotionRig {
    pub(crate) joints: Vec<Joint>,
    mask: Vec<bool>,
}
impl MotionRig {
    pub fn sorceress(joints: Vec<Joint>) -> Result<Self> {
        require(
            joints.len() == 181,
            "checked Sorceress profile requires bones",
        )?;
        let mut hasher = Sha256::new();
        for (i, joint) in joints.iter().enumerate() {
            require(
                joint.parent >= -1 && joint.parent < i as i32,
                "non-topological skeleton",
            )?;
            inverse(matrix(&joint.inverse_bind)?)?;
            hasher.update(joint.parent.to_le_bytes());
        }
        require(
            format!("{:x}", hasher.finalize())
                == "6224f7cb291fa435349e45a10bbc503acdff25eea94904f32218b45d9d724086",
            "source hierarchy differs from accepted profile",
        )?;
        let mask: Vec<bool> = (0..joints.len())
            .map(|i| {
                let mut p = i as i32;
                while p >= 0 && p != 4 {
                    p = joints[p as usize].parent;
                }
                p == 4
            })
            .collect();
        require(
            mask.iter().filter(|&&b| b).count() == 127,
            "source spine mask differs",
        )?;
        Ok(Self { joints, mask })
    }
    pub fn mask(&self) -> &[bool] {
        &self.mask
    }
    pub fn joints(&self) -> &[Joint] {
        &self.joints
    }
    /// Caller supplies original sampled local matrices, not re-decoded curves.
    pub fn blend_local_matrices(
        &self,
        run: &[Matrix],
        action: &[Matrix],
        weight: f32,
    ) -> Result<BlendedPose> {
        let run = run
            .iter()
            .map(AffinePose::from_row_matrix)
            .collect::<Result<Vec<_>>>()?;
        let action = action
            .iter()
            .map(AffinePose::from_row_matrix)
            .collect::<Result<Vec<_>>>()?;
        self.blend(&run, &action, weight)
    }
    pub(crate) fn blend(
        &self,
        run: &[AffinePose],
        action: &[AffinePose],
        weight: f32,
    ) -> Result<BlendedPose> {
        require(
            run.len() == self.joints.len() && action.len() == self.joints.len(),
            "local pose count differs from skeleton",
        )?;
        require(
            weight.is_finite() && (0. ..=1.).contains(&weight),
            "invalid upper-body weight",
        )?;
        let mut out = BlendedPose {
            local: Vec::with_capacity(181),
            world: Vec::with_capacity(181),
            skin: Vec::with_capacity(181),
            lower_global_max_error: 0.,
        };
        let mut pure = Vec::<Mat4>::with_capacity(181);
        for (i, joint) in self.joints.iter().enumerate() {
            let local = if self.mask[i] && weight > 0. {
                run[i].mix(&action[i], weight)
            } else {
                run[i].clone()
            }
            .to_row_matrix();
            let mut world = matrix(&local)?;
            let mut lower = matrix(&run[i].to_row_matrix())?;
            if joint.parent >= 0 {
                world = Mat4::from_cols_array(&out.world[joint.parent as usize]) * world;
                lower = pure[joint.parent as usize] * lower;
            }
            let global = world.to_cols_array();
            require(
                global.iter().all(|v| v.is_finite()),
                "nonfinite blended world",
            )?;
            if !self.mask[i] {
                for (a, b) in global.iter().zip(lower.to_cols_array()) {
                    out.lower_global_max_error = out.lower_global_max_error.max((a - b).abs());
                }
            }
            out.local.push(local);
            out.world.push(global);
            let skin = (world * matrix(&joint.inverse_bind)?).to_cols_array();
            require(
                skin.iter().all(|v| v.is_finite()),
                "nonfinite blended skin palette",
            )?;
            out.skin.push(skin);
            pure.push(lower);
        }
        require(
            out.lower_global_max_error <= 1e-5,
            "upper action changed lower-body pose",
        )?;
        Ok(out)
    }
    pub fn attach_rigid(
        &self,
        bone: usize,
        local: &Matrix,
        pose: &BlendedPose,
        actor_world: &Matrix,
    ) -> Result<Matrix> {
        require(
            bone < self.joints.len() && pose.world.len() == self.joints.len(),
            "attachment bone/pose mismatch",
        )?;
        let result =
            (matrix(actor_world)? * matrix(&pose.world[bone])? * matrix(local)?).to_cols_array();
        matrix(&result)?;
        Ok(result)
    }
}
/// Row-vector local * inverse(inverse_bind) * skin * actor_world.
/// Selected source attachment-local matrix must already be resolved by caller.
pub fn attachment_from_skin(
    local: &Matrix,
    inverse_bind: &Matrix,
    skin: &Matrix,
    actor_world: &Matrix,
) -> Result<Matrix> {
    let result =
        (matrix(actor_world)? * matrix(skin)? * inverse(matrix(inverse_bind)?)? * matrix(local)?)
            .to_cols_array();
    matrix(&result)?;
    Ok(result)
}
