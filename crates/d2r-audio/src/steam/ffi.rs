//! Minimal SDK4.8.1 public ABI. Exact header oracle is required before execution.
//! IPLCALL is __stdcall on Windows: system ABI (unified on Win64), C elsewhere.
use crate::Error;
use libloading::Library;
use std::{ffi::{c_void,c_char},path::Path};
pub type Handle=*mut c_void;
pub const VERSION:u32=0x040801;
#[repr(C)] #[derive(Clone,Copy,Default)] pub struct Vector {pub x:f32,pub y:f32,pub z:f32}
impl From<[f32;3]> for Vector {fn from(v:[f32;3])->Self{Self{x:v[0],y:v[1],z:v[2]}}}
#[repr(C)] pub struct ContextSettings {
 pub version:u32,pub log:Option<unsafe extern "system" fn(i32,*const c_char)>,
 pub allocate:Option<unsafe extern "system" fn(usize,usize)->*mut c_void>,
 pub free:Option<unsafe extern "system" fn(*mut c_void)>,pub simd:i32,pub flags:i32,
}
#[repr(C)] #[derive(Clone,Copy)] pub struct AudioSettings {pub rate:i32,pub frames:i32}
#[repr(C)] pub struct Buffer {pub channels:i32,pub frames:i32,pub data:*mut *mut f32}
#[repr(C)] #[derive(Clone,Copy)] pub struct SpeakerLayout {pub kind:i32,pub count:i32,pub speakers:*mut Vector}
#[repr(C)] pub struct PanningSettings {pub layout:SpeakerLayout}
#[repr(C)] pub struct PanningParams {pub direction:Vector}
#[repr(C)] pub struct HrtfSettings {pub kind:i32,pub filename:*const c_char,pub data:*const u8,pub bytes:i32,pub volume:f32,pub norm:i32}
#[repr(C)] pub struct BinauralSettings {pub hrtf:Handle}
#[repr(C)] pub struct BinauralParams {pub direction:Vector,pub interpolation:i32,pub blend:f32,pub hrtf:Handle,pub delays:*mut f32}
#[repr(C)] pub struct VirtualSettings {pub layout:SpeakerLayout,pub hrtf:Handle}
#[repr(C)] pub struct VirtualParams {pub hrtf:Handle}
type Release=unsafe extern "system" fn(*mut Handle);
type Reset=unsafe extern "system" fn(Handle);
type TailSize=unsafe extern "system" fn(Handle)->i32;
type Tail=unsafe extern "system" fn(Handle,*mut Buffer)->i32;
/// Kept alive until every associated handle is released. Never exposed to callers.
pub struct Api {
 pub context_create:unsafe extern "system" fn(*mut ContextSettings,*mut Handle)->i32,
 pub context_release:Release,
 pub hrtf_create:unsafe extern "system" fn(Handle,*mut AudioSettings,*mut HrtfSettings,*mut Handle)->i32,
 pub hrtf_release:Release,
 pub pan_create:unsafe extern "system" fn(Handle,*mut AudioSettings,*mut PanningSettings,*mut Handle)->i32,
 pub pan_release:Release,pub pan_reset:Reset,
 pub pan_apply:unsafe extern "system" fn(Handle,*mut PanningParams,*mut Buffer,*mut Buffer)->i32,
 pub bin_create:unsafe extern "system" fn(Handle,*mut AudioSettings,*mut BinauralSettings,*mut Handle)->i32,
 pub bin_release:Release,pub bin_reset:Reset,pub bin_tail_size:TailSize,pub bin_tail:Tail,
 pub bin_apply:unsafe extern "system" fn(Handle,*mut BinauralParams,*mut Buffer,*mut Buffer)->i32,
 pub virtual_create:unsafe extern "system" fn(Handle,*mut AudioSettings,*mut VirtualSettings,*mut Handle)->i32,
 pub virtual_release:Release,pub virtual_reset:Reset,pub virtual_tail_size:TailSize,pub virtual_tail:Tail,
 pub virtual_apply:unsafe extern "system" fn(Handle,*mut VirtualParams,*mut Buffer,*mut Buffer)->i32,
 _library:Library,
}
impl Api {
 pub fn load(path:&Path,hash:&str)->Result<Self,Error>{
  if !path.is_absolute() {return Err(Error::Input("SDK path must be explicit absolute path"));}
  let bytes=std::fs::read(path).map_err(|e|Error::Codec(e.to_string()))?;
  if crate::decode::hash(&bytes)!=hash{return Err(Error::Hash);}
  // Caller explicitly opts into this official hash-pinned native executable.
  // Resolve all entry points before creating any resources. No search fallback.
  let library=unsafe{Library::new(path)}.map_err(|e|Error::Codec(e.to_string()))?;
  macro_rules! s {($n:literal)=>{unsafe{*library.get(concat!($n,"\0").as_bytes()).map_err(|e|Error::Codec(e.to_string()))?}}}
  Ok(Self{
   context_create:s!("iplContextCreate"),context_release:s!("iplContextRelease"),
   hrtf_create:s!("iplHRTFCreate"),hrtf_release:s!("iplHRTFRelease"),
   pan_create:s!("iplPanningEffectCreate"),pan_release:s!("iplPanningEffectRelease"),pan_reset:s!("iplPanningEffectReset"),pan_apply:s!("iplPanningEffectApply"),
   bin_create:s!("iplBinauralEffectCreate"),bin_release:s!("iplBinauralEffectRelease"),bin_reset:s!("iplBinauralEffectReset"),bin_apply:s!("iplBinauralEffectApply"),bin_tail_size:s!("iplBinauralEffectGetTailSize"),bin_tail:s!("iplBinauralEffectGetTail"),
   virtual_create:s!("iplVirtualSurroundEffectCreate"),virtual_release:s!("iplVirtualSurroundEffectRelease"),virtual_reset:s!("iplVirtualSurroundEffectReset"),virtual_apply:s!("iplVirtualSurroundEffectApply"),virtual_tail_size:s!("iplVirtualSurroundEffectGetTailSize"),virtual_tail:s!("iplVirtualSurroundEffectGetTail"),_library:library,
  })
 }
}
/// Rust half of native target ABI comparison. Does not load the SDK or a device.
pub fn abi_description()->serde_json::Value {
 use std::mem::{size_of,align_of,offset_of};
 macro_rules! item {($t:ty,$($f:ident),+)=>{serde_json::json!({"size":size_of::<$t>(),"align":align_of::<$t>(),"offsets":[$(offset_of!($t,$f)),+]})};}
 serde_json::json!({"pointer":size_of::<usize>(),"version":VERSION,
 "ContextSettings":item!(ContextSettings,version,log,allocate,free,simd,flags),
 "Vector":item!(Vector,x,y,z),"AudioSettings":item!(AudioSettings,rate,frames),"Buffer":item!(Buffer,channels,frames,data),
 "SpeakerLayout":item!(SpeakerLayout,kind,count,speakers),"PanningSettings":item!(PanningSettings,layout),"PanningParams":item!(PanningParams,direction),
 "HrtfSettings":item!(HrtfSettings,kind,filename,data,bytes,volume,norm),"BinauralSettings":item!(BinauralSettings,hrtf),
 "BinauralParams":item!(BinauralParams,direction,interpolation,blend,hrtf,delays),"VirtualSettings":item!(VirtualSettings,layout,hrtf),"VirtualParams":item!(VirtualParams,hrtf),
 "enums":{"stereo":1,"surround51":3,"surround71":4,"hrtfDefault":0,"normNone":0,"bilinear":1,"tailRemaining":0,"tailComplete":1}})
}
