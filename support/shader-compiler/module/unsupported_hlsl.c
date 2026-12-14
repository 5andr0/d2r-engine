/* Restricted module: DXBC_TPF only. Unsupported source parsers fail explicitly.
 * Same three link guards as the reviewed probe; not a full upstream compiler. */
#include "hlsl.h"
#include <stdlib.h>
int hlsl_lexer_compile(struct hlsl_ctx *ctx, const struct vkd3d_shader_code *code)
{ (void)ctx; (void)code; abort(); }
struct hlsl_ir_node *hlsl_add_load_component(struct hlsl_ctx *ctx,
        struct hlsl_block *block, struct hlsl_ir_node *node,
        unsigned int component, const struct vkd3d_shader_location *location)
{ (void)ctx; (void)block; (void)node; (void)component; (void)location; abort(); }
int preproc_lexer_parse(const struct vkd3d_shader_compile_info *info,
        struct vkd3d_shader_code *out, struct vkd3d_shader_message_context *context)
{ (void)info; (void)out; (void)context; abort(); }
