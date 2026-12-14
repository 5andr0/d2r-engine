use super::{ffi::*,Layout,direction};
use crate::Error;
use std::{path::Path,ptr,marker::PhantomData,rc::Rc};
#[derive(Clone,Copy,Debug,serde::Serialize)]
pub enum OutputMode {Speakers(Layout),Headphones{bed:Layout,precise_channels:usize}}
#[derive(Clone,Copy,Debug,serde::Serialize)]
pub struct DspConfig {pub rate:u32,pub block_frames:usize,pub logical_capacity:usize,pub mode:OutputMode}
impl DspConfig {
 pub fn validate(self)->Result<Self,Error>{
  if !(8000..=192000).contains(&self.rate)||!matches!(self.block_frames,128|256|512|1024)||!(1..=256).contains(&self.logical_capacity){return Err(Error::Input("bounded DSP configuration"));}
  if let OutputMode::Headphones{precise_channels,..}=self.mode{if precise_channels>32{return Err(Error::Input("precise HRTF channel budget"));}}
  Ok(self)
 }
 pub fn output_channels(self)->usize{match self.mode{OutputMode::Speakers(l)=>l.channels().len(),OutputMode::Headphones{..}=>2}}
 pub fn bed(self)->Layout{match self.mode{OutputMode::Speakers(l)=>l,OutputMode::Headphones{bed,..}=>bed}}
 pub fn precise(self)->usize{match self.mode{OutputMode::Headphones{precise_channels,..}=>precise_channels,_=>0}}
}
/// Owner-thread-only DSP resources. Library outlives context and every effect.
/// Construct inside the worker; this deliberately is not Send/Sync.
pub struct Dsp {
 api:Api,context:Handle,hrtf:Handle,virtual_effect:Handle,
 panners:Vec<Handle>,binaural:Vec<Handle>,bin_tail:Vec<bool>,virtual_tail:bool,
 config:DspConfig,bed:Vec<f32>,scratch:Vec<f32>,output:Vec<f32>,bed_used:bool,
 _owner:PhantomData<Rc<()>>,
}
fn check(code:i32)->Result<(),Error>{if code==0{Ok(())}else{Err(Error::Codec(format!("Steam Audio status {code}")))}}
fn buffer(samples:&mut [f32],channels:usize,frames:usize,pointers:&mut [*mut f32;8])->Buffer{
 for (i,p) in pointers.iter_mut().enumerate().take(channels){*p=unsafe{samples.as_mut_ptr().add(i*frames)};}
 Buffer{channels:channels as i32,frames:frames as i32,data:pointers.as_mut_ptr()}
}
impl Dsp {
 /// `native_abi` must be the separately compiled exact-header oracle output for
 /// this native target, not a wasm32 report. Equality is checked before loading.
 pub fn open(path:&Path,hash:&str,native_abi:&serde_json::Value,config:DspConfig)->Result<Self,Error>{
  let config=config.validate()?;
  if native_abi!=&abi_description(){return Err(Error::Input("native C/Rust ABI oracle mismatch"));}
  let api=Api::load(path,hash)?;
  let mut d=Self{api,context:ptr::null_mut(),hrtf:ptr::null_mut(),virtual_effect:ptr::null_mut(),panners:Vec::with_capacity(config.logical_capacity*2),binaural:Vec::with_capacity(config.precise()),bin_tail:vec![false;config.precise()],virtual_tail:false,config,bed:vec![0.0;config.block_frames*config.bed().channels().len()],scratch:vec![0.0;config.block_frames*8],output:vec![0.0;config.block_frames*config.output_channels()],bed_used:false,_owner:PhantomData};
  let mut settings=ContextSettings{version:VERSION,log:None,allocate:None,free:None,simd:0,flags:0};
  check(unsafe{(d.api.context_create)(&mut settings,&mut d.context)})?;
  if d.context.is_null(){return Err(Error::Input("null SDK context"));}
  let mut audio=AudioSettings{rate:config.rate as i32,frames:config.block_frames as i32};
  let layout=SpeakerLayout{kind:config.bed().sdk(),count:0,speakers:ptr::null_mut()};
  for _ in 0..config.logical_capacity*2{
   let mut h=ptr::null_mut();let mut s=PanningSettings{layout};
   let status=unsafe{(d.api.pan_create)(d.context,&mut audio,&mut s,&mut h)};
   if !h.is_null(){d.panners.push(h);}check(status)?;
   if h.is_null(){return Err(Error::Input("null panner"));}
  }
  if matches!(config.mode,OutputMode::Headphones{..}){
   let mut hs=HrtfSettings{kind:0,filename:ptr::null(),data:ptr::null(),bytes:0,volume:1.0,norm:0};
   check(unsafe{(d.api.hrtf_create)(d.context,&mut audio,&mut hs,&mut d.hrtf)})?;
   if d.hrtf.is_null(){return Err(Error::Input("null HRTF"));}
   for _ in 0..config.precise(){let mut h=ptr::null_mut();let mut s=BinauralSettings{hrtf:d.hrtf};let status=unsafe{(d.api.bin_create)(d.context,&mut audio,&mut s,&mut h)};if !h.is_null(){d.binaural.push(h);}check(status)?;if h.is_null(){return Err(Error::Input("null binaural effect"));}}
   let mut s=VirtualSettings{layout,hrtf:d.hrtf};check(unsafe{(d.api.virtual_create)(d.context,&mut audio,&mut s,&mut d.virtual_effect)})?;
   if d.virtual_effect.is_null(){return Err(Error::Input("null virtual-surround effect"));}
  }
  Ok(d)
 }
 pub fn config(&self)->DspConfig{self.config}
 pub fn begin(&mut self){self.bed.fill(0.0);self.output.fill(0.0);self.bed_used=false;}
 pub fn reset_channel(&mut self,index:usize){if let Some(h)=self.panners.get(index){unsafe{(self.api.pan_reset)(*h)}}}
 pub fn reset_precise(&mut self,index:usize){if let Some(h)=self.binaural.get(index){unsafe{(self.api.bin_reset)(*h)};self.bin_tail[index]=false;}}
 pub fn point(&mut self,index:usize,precise:Option<usize>,input:&mut [f32],dir:[f32;3])->Result<(),Error>{
  let dir=direction(dir)?;let n=self.config.block_frames;
  if index>=self.panners.len()||input.len()!=n{return Err(Error::Input("point channel/block bound"));}
  let mut ip=[ptr::null_mut();8];let mut op=[ptr::null_mut();8];let mut ib=buffer(input,1,n,&mut ip);
  if let Some(i)=precise {
   let h=*self.binaural.get(i).ok_or(Error::Input("precise channel index"))?;
   let mut ob=buffer(&mut self.scratch,2,n,&mut op);
   let mut p=BinauralParams{direction:dir.into(),interpolation:1,blend:1.0,hrtf:self.hrtf,delays:ptr::null_mut()};
   let state=unsafe{(self.api.bin_apply)(h,&mut p,&mut ib,&mut ob)};
   if !(0..=1).contains(&state){return Err(Error::Input("invalid binaural tail state"));}
   self.bin_tail[i]=state==0;
   for (a,b) in self.output.iter_mut().zip(&self.scratch[..n*2]){*a+=*b;}
  }else{
   let c=self.config.bed().channels().len();let mut ob=buffer(&mut self.scratch,c,n,&mut op);let mut p=PanningParams{direction:dir.into()};
   let state=unsafe{(self.api.pan_apply)(self.panners[index],&mut p,&mut ib,&mut ob)};
   if state!=1{return Err(Error::Input("panning unexpectedly has tail"));}
   // The SDK panner must not invent a bass channel for ordinary point sources.
   if c>=6 && self.scratch[n*3..n*4].iter().any(|x|*x!=0.0){return Err(Error::Input("SDK point panner unexpectedly feeds LFE"));}
   for(a,b)in self.bed.iter_mut().zip(&self.scratch){*a+=*b;}self.bed_used=true;
  }
  Ok(())
 }
 /// Preserve explicitly labelled authored channel samples, including source LFE.
 /// No automatic downmix or upmix; subset labels must exist in this output bed.
 pub fn bed_channel(&mut self,input:&[f32],channel:super::Channel)->Result<(),Error>{
  let n=self.config.block_frames;if input.len()!=n{return Err(Error::Input("bed input frame count"));}
  let c=self.config.bed().channels().iter().position(|x|*x==channel).ok_or(Error::Input("authored channel absent from output"))?;
  for(a,b)in self.bed[c*n..(c+1)*n].iter_mut().zip(input){*a+=*b;}self.bed_used=true;Ok(())
 }
 pub fn precise_tail(&mut self,index:usize)->Result<(),Error>{
  if index>=self.binaural.len(){return Err(Error::Input("tail index"));}
  if !self.bin_tail[index]{return Ok(());}
  let n=self.config.block_frames;let mut op=[ptr::null_mut();8];let mut ob=buffer(&mut self.scratch,2,n,&mut op);
  let state=unsafe{(self.api.bin_tail)(self.binaural[index],&mut ob)};
  if !(0..=1).contains(&state){return Err(Error::Input("invalid tail result"));}self.bin_tail[index]=state==0;
  for(a,b)in self.output.iter_mut().zip(&self.scratch[..2*n]){*a+=*b;}Ok(())
 }
 pub fn tail_bound(&self)->Result<usize,Error>{
  let mut n=0i32;
  for h in &self.binaural{n=n.max(unsafe{(self.api.bin_tail_size)(*h)});}
  if !self.virtual_effect.is_null(){n=n.max(unsafe{(self.api.virtual_tail_size)(self.virtual_effect)});}
  if n<0||n as u32>self.config.rate*2{return Err(Error::Input("unexpected DSP tail bound"));}Ok(n as usize)
 }
 pub fn finish(&mut self,interleaved:&mut [f32])->Result<(),Error>{
  let n=self.config.block_frames;let c=self.config.output_channels();
  if interleaved.len()!=n*c{return Err(Error::Input("output block size"));}
  if self.virtual_effect.is_null(){self.output.copy_from_slice(&self.bed);}else if self.bed_used||self.virtual_tail {
   let mut ip=[ptr::null_mut();8];let mut op=[ptr::null_mut();8];let mut ob=buffer(&mut self.scratch,2,n,&mut op);
   let state=if self.bed_used{let mut ib=buffer(&mut self.bed,self.config.bed().channels().len(),n,&mut ip);let mut p=VirtualParams{hrtf:self.hrtf};unsafe{(self.api.virtual_apply)(self.virtual_effect,&mut p,&mut ib,&mut ob)}}else{unsafe{(self.api.virtual_tail)(self.virtual_effect,&mut ob)}};
   if !(0..=1).contains(&state){return Err(Error::Input("invalid virtual-surround tail"));}self.virtual_tail=state==0;
   for(a,b)in self.output.iter_mut().zip(&self.scratch[..n*2]){*a+=*b;}
  }
  if self.output.iter().any(|x|!x.is_finite()){return Err(Error::Input("nonfinite DSP output"));}
  for f in 0..n{for ch in 0..c{interleaved[f*c+ch]=self.output[ch*n+f];}}Ok(())
 }
}
impl Drop for Dsp {
 fn drop(&mut self){unsafe{
  for h in &mut self.binaural{(self.api.bin_release)(h);}
  for h in &mut self.panners{(self.api.pan_release)(h);}
  if !self.virtual_effect.is_null(){(self.api.virtual_release)(&mut self.virtual_effect);}
  if !self.hrtf.is_null(){(self.api.hrtf_release)(&mut self.hrtf);}
  if !self.context.is_null(){(self.api.context_release)(&mut self.context);}
 }}
}
