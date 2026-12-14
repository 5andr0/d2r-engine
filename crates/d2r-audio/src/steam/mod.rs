//! Explicit offline/native host spatial DSP. No device startup, reverb or world
//! authority inference. Native FFI is independent of the Emscripten worklet.
mod ffi;
mod dsp;
mod engine;
pub mod transport;
pub use dsp::{Dsp, DspConfig, OutputMode};
pub use engine::{FrameBatch,FrameUpdate,FrameAction,BlockCommit,Engine, Frame, Member, Notice, NoticeKind, Request, SourceRoute, VoiceKey,VoiceState};
pub use ffi::abi_description;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub enum Channel { FrontLeft, FrontRight, FrontCenter, Lfe, BackLeft, BackRight, SideLeft, SideRight }
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub enum Layout { Stereo, Surround51Back, Surround71 }
impl Layout {
    pub fn channels(self) -> &'static [Channel] {
        use Channel::*;
        match self {
            Self::Stereo => &[FrontLeft, FrontRight],
            Self::Surround51Back => &[FrontLeft, FrontRight, FrontCenter, Lfe, BackLeft, BackRight],
            Self::Surround71 => &[FrontLeft, FrontRight, FrontCenter, Lfe, BackLeft, BackRight, SideLeft, SideRight],
        }
    }
    pub(crate) fn sdk(self) -> i32 { match self {Self::Stereo=>1,Self::Surround51Back=>3,Self::Surround71=>4} }
    /// Exact named permutation only. Six channels does not imply back5.1.
    pub fn permutation(self, destination: &[Channel]) -> Result<Vec<usize>, crate::Error> {
        if destination.len()!=self.channels().len() { return Err(crate::Error::Input("layout channel count")); }
        let mut result=Vec::with_capacity(destination.len());
        for c in destination {
            let i=self.channels().iter().position(|x|x==c).ok_or(crate::Error::Input("unknown speaker mapping"))?;
            if result.contains(&i) { return Err(crate::Error::Input("duplicate speaker mapping")); }
            result.push(i);
        }
        Ok(result)
    }
}

pub(crate) fn direction(v: [f32;3]) -> Result<[f32;3],crate::Error> {
    if v.iter().any(|x|!x.is_finite()) {return Err(crate::Error::Input("nonfinite direction"));}
    let n=v.iter().map(|x|f64::from(*x).powi(2)).sum::<f64>().sqrt();
    if n<1e-12 {return Err(crate::Error::Input("coincident direction needs explicit policy"));}
    Ok(v.map(|x|(f64::from(x)/n) as f32))
}

#[cfg(test)]mod tests{
 use super::*;
 #[test]fn exact_named_permutation_not_count(){use Channel::*;assert_eq!(Layout::Surround51Back.permutation(&[FrontLeft,FrontRight,BackLeft,BackRight,FrontCenter,Lfe]).unwrap(),[0,1,4,5,2,3]);assert!(Layout::Surround51Back.permutation(&[FrontLeft,FrontRight,FrontCenter,Lfe,SideLeft,SideRight]).is_err());assert!(Layout::Stereo.permutation(&[FrontLeft,FrontLeft]).is_err());}
 #[test]fn no_default_direction_or_layout(){assert!(direction([0.0;3]).is_err());assert!(direction([f32::NAN,0.0,1.0]).is_err());assert_eq!(direction([0.0,0.0,-2.0]).unwrap(),[0.0,0.0,-1.0]);}
 #[test]fn bounds_and_headphone_budget(){let base=DspConfig{rate:44100,block_frames:128,logical_capacity:256,mode:OutputMode::Headphones{bed:Layout::Surround71,precise_channels:16}};assert_eq!(base.validate().unwrap().output_channels(),2);assert!(DspConfig{mode:OutputMode::Headphones{bed:Layout::Surround71,precise_channels:33},..base}.validate().is_err());assert!(DspConfig{logical_capacity:257,..base}.validate().is_err());}
 #[test]fn abi_description_is_target_native_not_wasm(){let a=abi_description();assert_eq!(a["pointer"].as_u64().unwrap(),std::mem::size_of::<usize>()as u64);assert_eq!(a["version"],0x040801);assert_eq!(a["enums"]["surround71"],4);}
}
