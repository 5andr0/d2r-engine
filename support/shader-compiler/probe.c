/* Public vkd3d 2.1 C-ABI/export/version probe. No game data or device APIs. */
#include <stddef.h>
#include <stdio.h>
#include <string.h>
#ifdef _WIN32
#include <windows.h>
#else
#include <dlfcn.h>
#endif
#include "vkd3d_shader.h"

#define ABI(type, size, alignment) \
    _Static_assert(sizeof(struct type) == size, #type " size"); \
    _Static_assert(_Alignof(struct type) == alignment, #type " alignment")
ABI(vkd3d_shader_code,16,8);
ABI(vkd3d_shader_compile_info,64,8);
ABI(vkd3d_shader_scan_descriptor_info,32,8);
ABI(vkd3d_shader_descriptor_info,28,4);
ABI(vkd3d_shader_resource_binding,32,4);
ABI(vkd3d_shader_interface_info,80,8);
_Static_assert(sizeof(void *) == 8 && sizeof(size_t) == 8 && sizeof(unsigned int) == 4, "64-bit C ABI");
#define OFF(type, field, value) _Static_assert(offsetof(struct type,field) == value,#type "." #field)
OFF(vkd3d_shader_code,code,0); OFF(vkd3d_shader_code,size,8);
OFF(vkd3d_shader_compile_info,type,0); OFF(vkd3d_shader_compile_info,next,8);
OFF(vkd3d_shader_compile_info,source,16); OFF(vkd3d_shader_compile_info,source_type,32);
OFF(vkd3d_shader_compile_info,target_type,36); OFF(vkd3d_shader_compile_info,options,40);
OFF(vkd3d_shader_compile_info,option_count,48); OFF(vkd3d_shader_compile_info,log_level,52);
OFF(vkd3d_shader_compile_info,source_name,56);
OFF(vkd3d_shader_scan_descriptor_info,type,0); OFF(vkd3d_shader_scan_descriptor_info,next,8);
OFF(vkd3d_shader_scan_descriptor_info,descriptors,16); OFF(vkd3d_shader_scan_descriptor_info,descriptor_count,24);
OFF(vkd3d_shader_descriptor_info,type,0); OFF(vkd3d_shader_descriptor_info,register_space,4);
OFF(vkd3d_shader_descriptor_info,register_index,8); OFF(vkd3d_shader_descriptor_info,resource_type,12);
OFF(vkd3d_shader_descriptor_info,resource_data_type,16); OFF(vkd3d_shader_descriptor_info,flags,20);
OFF(vkd3d_shader_descriptor_info,count,24);
OFF(vkd3d_shader_resource_binding,type,0); OFF(vkd3d_shader_resource_binding,register_space,4);
OFF(vkd3d_shader_resource_binding,register_index,8); OFF(vkd3d_shader_resource_binding,shader_visibility,12);
OFF(vkd3d_shader_resource_binding,flags,16); OFF(vkd3d_shader_resource_binding,binding,20);
OFF(vkd3d_shader_interface_info,type,0); OFF(vkd3d_shader_interface_info,next,8);
OFF(vkd3d_shader_interface_info,bindings,16); OFF(vkd3d_shader_interface_info,binding_count,24);
OFF(vkd3d_shader_interface_info,push_constant_buffers,32); OFF(vkd3d_shader_interface_info,push_constant_buffer_count,40);
OFF(vkd3d_shader_interface_info,combined_samplers,48); OFF(vkd3d_shader_interface_info,combined_sampler_count,56);
OFF(vkd3d_shader_interface_info,uav_counters,64); OFF(vkd3d_shader_interface_info,uav_counter_count,72);
_Static_assert(VKD3D_SHADER_STRUCTURE_TYPE_COMPILE_INFO==0 && VKD3D_SHADER_STRUCTURE_TYPE_INTERFACE_INFO==1
    && VKD3D_SHADER_STRUCTURE_TYPE_SCAN_DESCRIPTOR_INFO==2 && VKD3D_SHADER_SOURCE_DXBC_TPF==1
    && VKD3D_SHADER_TARGET_SPIRV_BINARY==1,"reviewed enum values");

#ifdef _WIN32
int wmain(int argc,wchar_t **argv)
#else
int main(int argc,char **argv)
#endif
{
    static const char *names[]={"vkd3d_shader_compile","vkd3d_shader_scan",
        "vkd3d_shader_free_shader_code","vkd3d_shader_free_messages",
        "vkd3d_shader_free_scan_descriptor_info","vkd3d_shader_get_version"};
    unsigned int major=0,minor=0; size_t i;
    PFN_vkd3d_shader_get_version version;
    const char *text;
#ifdef _WIN32
    HMODULE module;
    if(argc!=2 || !((argv[1][0] && argv[1][1]==L':' && (argv[1][2]==L'\\'||argv[1][2]==L'/'))
        || (argv[1][0]==L'\\'&&argv[1][1]==L'\\'))) {fputs("Expected an absolute local module path\n",stderr);return 2;}
    module=LoadLibraryExW(argv[1],NULL,0x100|0x800);
#else
    void *module;
    if(argc!=2 || argv[1][0]!='/') {fputs("Expected an absolute local module path\n",stderr);return 2;}
    module=dlopen(argv[1],RTLD_NOW|RTLD_LOCAL);
#endif
    if(!module) {fputs("Native compiler load failed\n",stderr);return 3;}
    for(i=0;i<sizeof(names)/sizeof(names[0]);++i) {
#ifdef _WIN32
        if(!GetProcAddress(module,names[i]))
#else
        if(!dlsym(module,names[i]))
#endif
        {fprintf(stderr,"Missing public symbol: %s\n",names[i]);return 4;}
    }
#ifdef _WIN32
    version=(PFN_vkd3d_shader_get_version)GetProcAddress(module,names[5]);
#else
    version=(PFN_vkd3d_shader_get_version)dlsym(module,names[5]);
#endif
    text=version(&major,&minor);
    if(major!=2 || minor!=1 || !text) {fputs("Expected reviewed version2.1\n",stderr);return 5;}
    printf("{\"public_abi\":true,\"required_exports\":6,\"major\":%u,\"minor\":%u,\"version\":\"",major,minor);
    for(;*text;++text) {unsigned char c=(unsigned char)*text;if(c=='"'||c=='\\')printf("\\%c",c);else if(c<32||c>126)printf("\\u%04x",c);else putchar(c);}
    puts("\",\"struct_sizes\":[16,64,32,28,32,80],\"alignments\":[8,8,8,4,4,8],\"offset_static_asserts\":true,\"device_calls\":0}");
#ifdef _WIN32
    FreeLibrary(module);
#else
    dlclose(module);
#endif
    return 0;
}
