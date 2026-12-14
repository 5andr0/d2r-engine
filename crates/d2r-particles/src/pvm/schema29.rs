// Generated from the frozen BSD-3-Clause WhiteoutFlakes field definitions (v29 + D2R turbulence
// registration), see crates/d2r-particles/src/LICENSE.whiteout. Field order = PKB field id.
#[rustfmt::skip]
pub(crate) fn schema(name: &str) -> Option<&'static [(&'static str, &'static str)]> {
    Some(match name {
        "CCompilerBlobCache" => &[("ClassName", "string"), ("Identifier", "uint"), ("Blob", "unknown[]"), ("GPUBindingPoints", "int[]"), ("RuntimeExternalsBlob", "unknown[]"), ("RuntimeExternalNames", "string[]"), ("RuntimeExternalMangledCalls", "string[]")],
        "CLayerCompileCache" => &[("ConstantData", "uint4[]"), ("RangeData", "uint4[]"), ("Fields", "link[]"), ("Attribs", "link[]"), ("AttribSamplers", "link[]"), ("Events", "link[]"), ("SpatialLayers", "link[]"), ("Samplers", "link[]"), ("Renderers", "link[]"), ("BlobCache_Backends", "link[]"), ("StringTable", "string[]"), ("RootEvent", "link"), ("UsageFlags", "uint"), ("HasEvolutionSideEffects", "bool"), ("NeedsEvolveOnDeath", "bool"), ("IsFrameSubdividable", "bool"), ("ActiveEvaluatorMask", "uint"), ("WaitingState_Spawn", "uint"), ("WaitingState_TimeVarying", "uint"), ("WaitingState_TimeFixed", "uint4"), ("LayerName", "string"), ("PreferredSimLocation", "int"), ("PreferredStorageSize", "int"), ("PreferredLocalization", "int"), ("FeatureFlags", "uint"), ("RandomSeedModifier", "uint"), ("LODMetricOverride", "bool"), ("LODDistanceMin", "float"), ("LODDistanceMax", "float"), ("PrewarmPreferredSubdivision", "int"), ("PrewarmMaxTickDelta", "float"), ("PrewarmMaxTickCount", "uint")],
        "CLayerCompileCacheAttrib" => &[("AttrName", "string"), ("AttrDescription", "string_localized"), ("AttrType", "uint"), ("AttrDataSemantic", "int"), ("AttrFlags", "uint"), ("AttrMinI4", "int4"), ("AttrMaxI4", "int4"), ("AttrDefaultValueI4", "int4"), ("AttrMinF4", "float4"), ("AttrMaxF4", "float4"), ("AttrDefaultValueF4", "float4")],
        "CLayerCompileCacheEvent" => &[("EventName", "string"), ("EventFlags", "uint"), ("EventPayload", "link[]"), ("EventPayloadSizeInBytes", "uint")],
        "CLayerCompileCacheEventPayload" => &[("PayloadName", "string"), ("PayloadType", "uint"), ("PayloadFootprintInBytes", "uint"), ("PayloadFlags", "uint"), ("PayloadKind", "uint"), ("PayloadRangeSlot", "uint")],
        "CLayerCompileCacheField" => &[("FieldNameID", "uint"), ("FieldType", "uint"), ("FieldStorageSize", "uint"), ("FieldFlags", "uint"), ("FieldConstantSlot", "int"), ("FieldRangeSlot", "int")],
        "CLayerCompileCacheRenderer" => &[("RendererClass", "int"), ("Streams", "link[]"), ("Properties", "link[]"), ("RendererUID", "uint"), ("FeatureSetPath", "string")],
        "CLayerCompileCacheRendererParticleInput" => &[("Semantic", "uint"), ("IndexInStorage", "uint"), ("AdditionalFieldName", "string"), ("AdditionalFieldType", "int")],
        "CLayerCompileCacheRendererProperty" => &[("PropertyName", "string"), ("PropertyType", "int"), ("PropertyValueNumeric", "uint4"), ("PropertyValueStr", "string"), ("PropertySemantic", "int")],
        "CLayerCompileCacheSampler" => &[("SamplerName", "string"), ("Sampler", "link"), ("SamplerData", "string"), ("SamplerType", "int"), ("SamplerUsageFlags", "uint")],
        "CLayerGraphCompileCache" => &[("BuildVersionName", "string"), ("EntryPointID", "int"), ("EntrySlots", "link[]"), ("LayerSlots", "link[]"), ("EventSlots", "int[]"), ("BroadSlots", "link[]"), ("CoordinateSystem", "uint4")],
        "CLayerGraphCompileCache_EntrySlot" => &[("EntryName", "string_unicode"), ("EventSlot", "int")],
        "CLayerGraphCompileCache_EventSlot" => &[("EventName", "string"), ("ParentLayerSlot", "int"), ("LayerTargets", "int[]"), ("BroadTargets", "int[]")],
        "CLayerGraphCompileCache_LayerSlot" => &[("LayerCache", "link"), ("ParentEventSlots", "int[]"), ("EventSlots", "int[]")],
        "CParticleAttributeDeclaration" => &[("ExportedName", "string"), ("ExportedType", "int"), ("CategoryName", "string_localized"), ("Description", "string_localized"), ("Semantic", "int"), ("UseSlider", "bool"), ("HasMin", "bool"), ("HasMax", "bool"), ("DefaultValueF1", "float"), ("DefaultValueF2", "float2"), ("DefaultValueF3", "float3"), ("DefaultValueF3C", "float3"), ("DefaultValueF3D", "float3"), ("DefaultValueF3S", "float3"), ("DefaultValueF4", "float4"), ("DefaultValueF4C", "float4"), ("DefaultValueI1", "int"), ("DefaultValueI2", "int2"), ("DefaultValueI3", "int3"), ("DefaultValueI3D", "int3"), ("DefaultValueI3S", "int3"), ("DefaultValueI4", "int4"), ("DefaultValueB1", "bool"), ("DefaultValueB2", "bool2"), ("DefaultValueB3", "bool3"), ("DefaultValueB4", "bool4"), ("DefaultValueO", "float3"), ("MinValueF1", "float"), ("MinValueF2", "float2"), ("MinValueF3", "float3"), ("MinValueF3D", "float3"), ("MinValueF3S", "float3"), ("MinValueF4", "float4"), ("MinValueI1", "int"), ("MinValueI2", "int2"), ("MinValueI3", "int3"), ("MinValueI3D", "int3"), ("MinValueI3S", "int3"), ("MinValueI4", "int4"), ("MaxValueF1", "float"), ("MaxValueF2", "float2"), ("MaxValueF3", "float3"), ("MaxValueF3D", "float3"), ("MaxValueF3S", "float3"), ("MaxValueF4", "float4"), ("MaxValueI1", "int"), ("MaxValueI2", "int2"), ("MaxValueI3", "int3"), ("MaxValueI3D", "int3"), ("MaxValueI3S", "int3"), ("MaxValueI4", "int4"), ("Pinned", "bool")],
        "CParticleAttributeList" => &[("AttributeList", "link[]"), ("SamplerList", "link[]")],
        "CParticleEffect" => &[("LayerGraph", "link"), ("LayerGraphCompileCaches", "link[]"), ("Templates", "link[]"), ("AttributeFlatList", "link"), ("BoundsMode", "int"), ("StaticBoundsMin", "float3"), ("StaticBoundsMax", "float3"), ("LODMetricOverride", "bool"), ("LODDistanceMin", "float"), ("LODDistanceMax", "float"), ("EnablePrewarm", "bool"), ("PrewarmTime", "float"), ("PrewarmMaxTickDelta", "float"), ("PrewarmMaxTickCount", "uint")],
        "CParticleNodePinIn" => &[("SelfName", "string"), ("Type", "int"), ("Visible", "bool"), ("ExportInParent", "bool"), ("Owner", "link"), ("BaseType", "int"), ("ConnectedPins", "link[]"), ("ValueF", "float4"), ("ValueI", "int4"), ("ValueB", "bool4"), ("ValueD", "string")],
        "CParticleNodePinOut" => &[("SelfName", "string"), ("Type", "int"), ("Visible", "bool"), ("ExportInParent", "bool"), ("Owner", "link"), ("BaseType", "int"), ("ConnectedPins", "link[]")],
        "CParticleNodeSamplerData_Curve" => &[("CustomName", "string_localized"), ("Description", "string_localized"), ("Active", "bool"), ("ExecStage", "uint"), ("ExecFrequency", "uint"), ("InputPins", "link[]"), ("OutputPins", "link[]"), ("WorkspacePosition", "int2"), ("WorkspaceRollupState", "int"), ("HasTimeBounds", "bool"), ("ValueType", "uint"), ("Interpolator", "uint"), ("MinLimits", "float4"), ("MaxLimits", "float4"), ("Quality", "uint"), ("IsLoopedCurve", "bool"), ("NeverOptimize", "bool"), ("Times", "float[]"), ("FloatValues", "float[]"), ("FloatTangents", "float[]"), ("Annotations", "link[]")],
        "CParticleNodeSamplerData_EventStream" => &[("CustomName", "string_localized"), ("Description", "string_localized"), ("Active", "bool"), ("ExecStage", "uint"), ("ExecFrequency", "uint"), ("InputPins", "link[]"), ("OutputPins", "link[]"), ("WorkspacePosition", "int2"), ("WorkspaceRollupState", "int"), ("NeverOptimize", "bool"), ("EventSource", "int"), ("Times", "float[]"), ("Payload", "link[]"), ("Annotations", "link[]")],
        // Shape: D2R native registration order (base sampler NeverOptimize = id 9, then the Shape fields in
        // registration order; bool/enum registrars and member offsets agree). Replaces the v29
        // reference order, which decoded the Meteor target indicator ShapeType as 0.4f.
        "CParticleNodeSamplerData_Shape" => &[("CustomName", "string_localized"), ("Description", "string_localized"), ("Active", "bool"), ("ExecStage", "uint"), ("ExecFrequency", "uint"), ("InputPins", "link[]"), ("OutputPins", "link[]"), ("WorkspacePosition", "int2"), ("WorkspaceRollupState", "int"), ("NeverOptimize", "bool"), ("SampleDimensionality", "uint"), ("ShapeType", "int"), ("BoxDimensions", "float3"), ("Radius", "float"), ("InnerRadius", "float"), ("NormalizedInnerRadius", "float"), ("Height", "float"), ("Hemisphere", "bool"), ("NonUniformScale", "float3"), ("MeshResource", "string"), ("MeshScale", "float3"), ("MeshSamplingMode", "uint"), ("SubMeshIndex", "uint"), ("DefaultUvStream", "uint"), ("DefaultColorStream", "uint"), ("DensityColorStream", "uint"), ("DensityChannel", "uint"), ("TransformTranslate", "bool"), ("TransformRotate", "bool"), ("Position", "float3"), ("Orientation", "float3")],
        "CParticleNodeSamplerData_Text" => &[("CustomName", "string_localized"), ("Description", "string_localized"), ("Active", "bool"), ("ExecStage", "uint"), ("ExecFrequency", "uint"), ("InputPins", "link[]"), ("OutputPins", "link[]"), ("WorkspacePosition", "int2"), ("WorkspaceRollupState", "int"), ("NeverOptimize", "bool"), ("DataSource", "uint"), ("InlineText", "string"), ("ExternalResource", "string"), ("FontFile", "string"), ("UseKerning", "bool")],
        "CParticleNodeSamplerData_Turbulence" => &[("CustomName", "string_localized"), ("Description", "string_localized"), ("Active", "bool"), ("ExecStage", "uint"), ("ExecFrequency", "uint"), ("InputPins", "link[]"), ("OutputPins", "link[]"), ("WorkspacePosition", "int2"), ("WorkspaceRollupState", "int"), ("NeverOptimize", "bool"), ("GlobalScale", "float"), ("Strength", "float"), ("WrapSide", "bool"), ("WrapVertical", "bool"), ("WrapDepth", "bool"), ("WrapTime", "bool"), ("FlowFactor", "float"), ("DivergenceFactor", "float"), ("InitialSeed", "uint"), ("DataSource", "uint"), ("VectorFieldResource", "string"), ("Filtering", "int"), ("Wavelength", "float"), ("TimeRandomVariation", "float"), ("Octaves", "uint"), ("Lacunarity", "float"), ("Gain", "float"), ("Interpolator", "int"), ("TimeScale", "float"), ("TimeBase", "float"), ("FastFakeFlow", "bool"), ("GainMultiplier", "float")],
        _ => return None,
    })
}

#[rustfmt::skip]
pub(crate) fn intern_kind(name: &str) -> std::borrow::Cow<'static, str> {
    use std::borrow::Cow;
    match name {
        "CCompilerBlobCache" => Cow::Borrowed("CCompilerBlobCache"),
        "CLayerCompileCache" => Cow::Borrowed("CLayerCompileCache"),
        "CLayerCompileCacheAttrib" => Cow::Borrowed("CLayerCompileCacheAttrib"),
        "CLayerCompileCacheEvent" => Cow::Borrowed("CLayerCompileCacheEvent"),
        "CLayerCompileCacheEventPayload" => Cow::Borrowed("CLayerCompileCacheEventPayload"),
        "CLayerCompileCacheField" => Cow::Borrowed("CLayerCompileCacheField"),
        "CLayerCompileCacheRenderer" => Cow::Borrowed("CLayerCompileCacheRenderer"),
        "CLayerCompileCacheRendererParticleInput" => Cow::Borrowed("CLayerCompileCacheRendererParticleInput"),
        "CLayerCompileCacheRendererProperty" => Cow::Borrowed("CLayerCompileCacheRendererProperty"),
        "CLayerCompileCacheSampler" => Cow::Borrowed("CLayerCompileCacheSampler"),
        "CLayerGraphCompileCache" => Cow::Borrowed("CLayerGraphCompileCache"),
        "CLayerGraphCompileCache_EntrySlot" => Cow::Borrowed("CLayerGraphCompileCache_EntrySlot"),
        "CLayerGraphCompileCache_EventSlot" => Cow::Borrowed("CLayerGraphCompileCache_EventSlot"),
        "CLayerGraphCompileCache_LayerSlot" => Cow::Borrowed("CLayerGraphCompileCache_LayerSlot"),
        "CParticleAttributeDeclaration" => Cow::Borrowed("CParticleAttributeDeclaration"),
        "CParticleAttributeList" => Cow::Borrowed("CParticleAttributeList"),
        "CParticleEffect" => Cow::Borrowed("CParticleEffect"),
        "CParticleNodePinIn" => Cow::Borrowed("CParticleNodePinIn"),
        "CParticleNodePinOut" => Cow::Borrowed("CParticleNodePinOut"),
        "CParticleNodeSamplerData_Curve" => Cow::Borrowed("CParticleNodeSamplerData_Curve"),
        "CParticleNodeSamplerData_EventStream" => Cow::Borrowed("CParticleNodeSamplerData_EventStream"),
        "CParticleNodeSamplerData_Shape" => Cow::Borrowed("CParticleNodeSamplerData_Shape"),
        "CParticleNodeSamplerData_Text" => Cow::Borrowed("CParticleNodeSamplerData_Text"),
        "CParticleNodeSamplerData_Turbulence" => Cow::Borrowed("CParticleNodeSamplerData_Turbulence"),
        _ => Cow::Owned(name.to_owned()),
    }
}
/// D2R_SOURCE_TURBULENCE registration (always selected by the live_particles flag set).
#[rustfmt::skip]
pub(crate) const D2R_TURBULENCE: &[(&str, &str)] = &[("CustomName", "string_localized"), ("Description", "string_localized"), ("Active", "bool"), ("ExecStage", "uint"), ("ExecFrequency", "uint"), ("InputPins", "link[]"), ("OutputPins", "link[]"), ("WorkspacePosition", "int2"), ("WorkspaceRollupState", "int"), ("NeverOptimize", "bool"), ("GlobalScale", "float"), ("Strength", "float"), ("DataSource", "uint"), ("VectorFieldResource", "string"), ("WrapSide", "bool"), ("WrapVertical", "bool"), ("WrapDepth", "bool"), ("WrapTime", "bool"), ("Filtering", "int"), ("Wavelength", "float"), ("Octaves", "uint"), ("Lacunarity", "float"), ("Gain", "float"), ("Interpolator", "int"), ("TimeScale", "float"), ("TimeBase", "float"), ("TimeRandomVariation", "float"), ("FlowFactor", "float"), ("DivergenceFactor", "float"), ("InitialSeed", "uint"), ("FastFakeFlow", "bool"), ("GainMultiplier", "float")];
/// shape_sampler off switch (`D2R_SHAPE_V29=1`): the previous v29 reference Shape order.
pub(crate) const V29_SHAPE: &[(&str, &str)] = &[("CustomName", "string_localized"), ("Description", "string_localized"), ("Active", "bool"), ("ExecStage", "uint"), ("ExecFrequency", "uint"), ("InputPins", "link[]"), ("OutputPins", "link[]"), ("WorkspacePosition", "int2"), ("WorkspaceRollupState", "int"), ("NormalizedInnerRadius", "float"), ("Height", "float"), ("Radius", "float"), ("BoxDimensions", "float3"), ("SampleDimensionality", "uint"), ("ShapeType", "int"), ("MeshResource", "string"), ("InnerRadius", "float"), ("Hemisphere", "bool"), ("NonUniformScale", "float3"), ("MeshSamplingMode", "uint"), ("SubMeshIndex", "uint"), ("DefaultUvStream", "uint"), ("DefaultColorStream", "uint"), ("DensityColorStream", "uint"), ("DensityChannel", "uint"), ("TransformRotate", "bool"), ("Orientation", "float3"), ("TransformTranslate", "bool"), ("NeverOptimize", "bool"), ("MeshScale", "float3"), ("Position", "float3")];
