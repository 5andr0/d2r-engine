#include <phonon.h>
#include <cstdio>
#include <cstddef>
#include <type_traits>
// Exact official header, native target compiler; never link or load the SDK.
static_assert(sizeof(IPLint32)==4 && sizeof(IPLfloat32)==4);
using ContextCreate=IPLerror(IPLCALL*)(IPLContextSettings*,IPLContext*);
static_assert(std::is_same_v<decltype(&iplContextCreate),ContextCreate>);
int main(){
 std::printf("{\"pointer\":%zu,\"version\":%u",sizeof(void*),STEAMAUDIO_VERSION);
 std::printf(",\"ContextSettings\":{\"size\":%zu,\"align\":%zu,\"offsets\":[%zu,%zu,%zu,%zu,%zu,%zu]}",sizeof(IPLContextSettings),alignof(IPLContextSettings),offsetof(IPLContextSettings,version),offsetof(IPLContextSettings,logCallback),offsetof(IPLContextSettings,allocateCallback),offsetof(IPLContextSettings,freeCallback),offsetof(IPLContextSettings,simdLevel),offsetof(IPLContextSettings,flags));
 std::printf(",\"Vector\":{\"size\":%zu,\"align\":%zu,\"offsets\":[%zu,%zu,%zu]}",sizeof(IPLVector3),alignof(IPLVector3),offsetof(IPLVector3,x),offsetof(IPLVector3,y),offsetof(IPLVector3,z));
 std::printf(",\"AudioSettings\":{\"size\":%zu,\"align\":%zu,\"offsets\":[%zu,%zu]}",sizeof(IPLAudioSettings),alignof(IPLAudioSettings),offsetof(IPLAudioSettings,samplingRate),offsetof(IPLAudioSettings,frameSize));
 std::printf(",\"Buffer\":{\"size\":%zu,\"align\":%zu,\"offsets\":[%zu,%zu,%zu]}",sizeof(IPLAudioBuffer),alignof(IPLAudioBuffer),offsetof(IPLAudioBuffer,numChannels),offsetof(IPLAudioBuffer,numSamples),offsetof(IPLAudioBuffer,data));
 std::printf(",\"SpeakerLayout\":{\"size\":%zu,\"align\":%zu,\"offsets\":[%zu,%zu,%zu]}",sizeof(IPLSpeakerLayout),alignof(IPLSpeakerLayout),offsetof(IPLSpeakerLayout,type),offsetof(IPLSpeakerLayout,numSpeakers),offsetof(IPLSpeakerLayout,speakers));
 std::printf(",\"PanningSettings\":{\"size\":%zu,\"align\":%zu,\"offsets\":[%zu]}",sizeof(IPLPanningEffectSettings),alignof(IPLPanningEffectSettings),offsetof(IPLPanningEffectSettings,speakerLayout));
 std::printf(",\"PanningParams\":{\"size\":%zu,\"align\":%zu,\"offsets\":[%zu]}",sizeof(IPLPanningEffectParams),alignof(IPLPanningEffectParams),offsetof(IPLPanningEffectParams,direction));
 std::printf(",\"HrtfSettings\":{\"size\":%zu,\"align\":%zu,\"offsets\":[%zu,%zu,%zu,%zu,%zu,%zu]}",sizeof(IPLHRTFSettings),alignof(IPLHRTFSettings),offsetof(IPLHRTFSettings,type),offsetof(IPLHRTFSettings,sofaFileName),offsetof(IPLHRTFSettings,sofaData),offsetof(IPLHRTFSettings,sofaDataSize),offsetof(IPLHRTFSettings,volume),offsetof(IPLHRTFSettings,normType));
 std::printf(",\"BinauralSettings\":{\"size\":%zu,\"align\":%zu,\"offsets\":[%zu]}",sizeof(IPLBinauralEffectSettings),alignof(IPLBinauralEffectSettings),offsetof(IPLBinauralEffectSettings,hrtf));
 std::printf(",\"BinauralParams\":{\"size\":%zu,\"align\":%zu,\"offsets\":[%zu,%zu,%zu,%zu,%zu]}",sizeof(IPLBinauralEffectParams),alignof(IPLBinauralEffectParams),offsetof(IPLBinauralEffectParams,direction),offsetof(IPLBinauralEffectParams,interpolation),offsetof(IPLBinauralEffectParams,spatialBlend),offsetof(IPLBinauralEffectParams,hrtf),offsetof(IPLBinauralEffectParams,peakDelays));
 std::printf(",\"VirtualSettings\":{\"size\":%zu,\"align\":%zu,\"offsets\":[%zu,%zu]}",sizeof(IPLVirtualSurroundEffectSettings),alignof(IPLVirtualSurroundEffectSettings),offsetof(IPLVirtualSurroundEffectSettings,speakerLayout),offsetof(IPLVirtualSurroundEffectSettings,hrtf));
 std::printf(",\"VirtualParams\":{\"size\":%zu,\"align\":%zu,\"offsets\":[%zu]}",sizeof(IPLVirtualSurroundEffectParams),alignof(IPLVirtualSurroundEffectParams),offsetof(IPLVirtualSurroundEffectParams,hrtf));
 std::printf(",\"enums\":{\"stereo\":%d,\"surround51\":%d,\"surround71\":%d,\"hrtfDefault\":%d,\"normNone\":%d,\"bilinear\":%d,\"tailRemaining\":%d,\"tailComplete\":%d}}\n",IPL_SPEAKERLAYOUTTYPE_STEREO,IPL_SPEAKERLAYOUTTYPE_SURROUND_5_1,IPL_SPEAKERLAYOUTTYPE_SURROUND_7_1,IPL_HRTFTYPE_DEFAULT,IPL_HRTFNORMTYPE_NONE,IPL_HRTFINTERPOLATION_BILINEAR,IPL_AUDIOEFFECTSTATE_TAILREMAINING,IPL_AUDIOEFFECTSTATE_TAILCOMPLETE);
}
