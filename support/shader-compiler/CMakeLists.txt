cmake_minimum_required(VERSION 3.20)
project(d2r_shader_compiler LANGUAGES C)
if(NOT CMAKE_SIZEOF_VOID_P EQUAL 8)
  message(FATAL_ERROR "The reviewed public compiler ABI requires a 64-bit target")
endif()
if(NOT WIN32 AND NOT APPLE)
  message(FATAL_ERROR "This source recipe is reviewed for Windows and native Apple Silicon only")
endif()
if(APPLE AND NOT CMAKE_OSX_ARCHITECTURES STREQUAL "arm64")
  message(FATAL_ERROR "Select the native arm64 architecture explicitly")
endif()

# Unmodified upstream source is acquired as a build dependency, not Git source.
# Existing roots are checked without writes; offline mode never downloads.
include("${CMAKE_CURRENT_SOURCE_DIR}/AcquireSources.cmake")
d2r_compiler_acquire_sources(dependency_root)

include(CheckSymbolExists)
include(CheckIncludeFile)
if(MSVC)
  check_symbol_exists(_strtof_l "stdlib.h;locale.h" HAVE__STRTOF_L)
  if(NOT HAVE__STRTOF_L)
    message(FATAL_ERROR "Required MSVC locale API unavailable")
  endif()
else()
  check_symbol_exists(strtof_l "stdlib.h;locale.h" HAVE_STRTOF_L)
  check_symbol_exists(newlocale "locale.h" HAVE_NEWLOCALE)
  check_symbol_exists(freelocale "locale.h" HAVE_FREELOCALE)
  check_include_file(pthread.h HAVE_PTHREAD_H)
  if(NOT HAVE_STRTOF_L OR NOT HAVE_NEWLOCALE OR NOT HAVE_FREELOCALE OR NOT HAVE_PTHREAD_H)
    message(FATAL_ERROR "Native thread/locale APIs missing; no process-global locale fallback")
  endif()
endif()
set(HAVE_SPIRV_UNIFIED1_SPIRV_H 1)
set(HAVE_SPIRV_UNIFIED1_GLSL_STD_450_H 1)
configure_file(module/config.h.in generated/config.h)
configure_file(module/vkd3d_version.h.in generated/vkd3d_version.h COPYONLY)
set(upstream "${dependency_root}/vendor/vkd3d-2.1")
set(compiler_sources
  libs/vkd3d-shader/checksum.c libs/vkd3d-shader/d3d_asm.c
  libs/vkd3d-shader/d3dbc.c libs/vkd3d-shader/dxbc.c
  libs/vkd3d-shader/dxil.c libs/vkd3d-shader/fx.c
  libs/vkd3d-shader/glsl.c libs/vkd3d-shader/hlsl.c
  libs/vkd3d-shader/hlsl_codegen.c libs/vkd3d-shader/hlsl_constant_ops.c
  libs/vkd3d-shader/ir.c libs/vkd3d-shader/msl.c
  libs/vkd3d-shader/spirv.c libs/vkd3d-shader/tpf.c
  libs/vkd3d-shader/vkd3d_shader_main.c libs/vkd3d-common/debug.c
  libs/vkd3d-common/error.c libs/vkd3d-common/memory.c libs/vkd3d-common/utf8.c)
list(TRANSFORM compiler_sources PREPEND "${upstream}/")
add_library(vkd3d_shader10 SHARED ${compiler_sources} module/unsupported_hlsl.c)
set_target_properties(vkd3d_shader10 PROPERTIES C_STANDARD 11 C_STANDARD_REQUIRED ON)
target_include_directories(vkd3d_shader10 PRIVATE
  "${CMAKE_CURRENT_BINARY_DIR}/generated" "${upstream}/include"
  "${upstream}/include/private" "${upstream}/libs/vkd3d-shader"
  "${dependency_root}/vendor/SPIRV-Headers/include")
target_compile_definitions(vkd3d_shader10 PRIVATE LIBVKD3D_SHADER_SOURCE _CRT_SECURE_NO_WARNINGS _USE_MATH_DEFINES)
if(MSVC)
  target_include_directories(vkd3d_shader10 PRIVATE module/windows)
  target_compile_options(vkd3d_shader10 PRIVATE /utf-8)
else()
  find_package(Threads REQUIRED)
  target_link_libraries(vkd3d_shader10 PRIVATE Threads::Threads)
endif()

add_executable(shader_compiler_abi probe.c)
set_target_properties(shader_compiler_abi PROPERTIES C_STANDARD 11 C_STANDARD_REQUIRED ON)
target_include_directories(shader_compiler_abi PRIVATE "${upstream}/include")
target_link_libraries(shader_compiler_abi PRIVATE ${CMAKE_DL_LIBS})
if(MSVC)
  target_compile_options(shader_compiler_abi PRIVATE /utf-8 /W4)
endif()
enable_testing()
add_test(NAME compiler_public_abi COMMAND shader_compiler_abi "$<TARGET_FILE:vkd3d_shader10>")
# The compiler remains replaceable; the ABI executable has no static compiler link.
