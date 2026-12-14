// Authored observational diagnostic.
// Original VS and HS remain untouched. This does not implement terrain DS math
// and MUST NOT replace the original DS in the original full-pipeline test.
// No original game shader or geometry is embedded here.
struct OriginalPatchConstants
{
    float edges[3] : SV_TessFactor;
    float inside : SV_InsideTessFactor;
};
// Declare the actual original 3-control-point interface even though observation
// reads no control-point lane. The minimal CPU compile otherwise reports zero
// input control points; it must not silently change the original HS/DS boundary.
struct OriginalControlPoint
{
    float4 clip : SV_POSITION;
    float4 position : POSITION;
    float3 viewPosition : POS_VS;
    float3 worldPosition : POS_WS;
    float3 viewNormal : NORMAL_VS;
    float4 viewTangent : TANGENT_VS;
};
[domain("tri")]
uint4 main(OriginalPatchConstants constants,
    const OutputPatch<OriginalControlPoint, 3> controls,
    float3 location : SV_DomainLocation, uint patch : SV_PrimitiveID)
    : DOMAIN_BITS
{
    return uint4(asuint(location), patch);
}
