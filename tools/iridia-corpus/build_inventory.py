"""Freeze a tiered source/caller/evidence inventory without changing acceptance."""
import argparse
import collections
import hashlib
import json
from pathlib import Path
import re
import subprocess

def read(p):return json.loads(p.read_text(encoding='utf-8-sig'))
def sha(p):return hashlib.sha256(p.read_bytes()).hexdigest()
def pin(p):return dict(path=str(p.resolve()),bytes=p.stat().st_size,sha256=sha(p))
def main():
    ap=argparse.ArgumentParser(description=__doc__);ap.add_argument('--root',type=Path,required=True)
    ap.add_argument('--worktree',type=Path,required=True);ap.add_argument('--baseline',type=Path,required=True)
    a=ap.parse_args();r=a.root.resolve();w=a.worktree.resolve();b=a.baseline.resolve()
    constructors=read(b/'CONSTRUCTORS01.json');contracts=read(b/'CALLER_CONTRACTS01.json')
    trial={x['case']['sha256']:x for x in map(json.loads,(r/'artifacts/research/iridia-eval-20261109/results.jsonl').read_text().splitlines())}
    cases=constructors['registered_constructor_cases'];hashes={x['source']['dxbc_sha256']for x in cases}
    assert len(cases)==30 and len(hashes)==24
    current=[]
    for x in contracts['cases']:
        h=x['source']['dxbc_sha256'];old=trial[h]['result']
        current.append(dict(x,retained_trial_status=old['status'],retained_trial_notes=old.get('notes'),
                            new_compiler_readiness='NOT_ESTABLISHED_BY_BASELINE_EVIDENCE'))
    foliage_path=r/'artifacts/rust-migration192/shader/foliage41/HELD_IRIDIA13.json'
    foliage=read(foliage_path);extra=[]
    for x in foliage['stageInventory']:
        p=x['sourceIdentity']['profile'];h=p['dxbc_sha256']
        extra.append(dict(family='foliage41-held-CPU',source=p,resources=x['resources'],entrypoint_usage=x['entrypointUsage'],
                          legacy_WGSL_sha256=x['finalWGSL_SHA256'],in_MAIN69=False,
                          accepted_scope='FROZEN_CPU_PAIR_ONLY_NO_AUTHENTIC_RENDER',
                          trial_status=trial[h]['result']['status'],new_compiler_readiness='NOT_ESTABLISHED'))
    terrain=[x for x in constructors['separate_terrain_constructors']if x['family']=='terrain-original-source']
    for x in terrain:
        h=x['source']['dxbc_sha256'];extra.append(dict(x,trial_status=trial[h]['result']['status'],
            accepted_scope='SOURCE_IDENTITY_COMPOSITION_AND_QUALIFIED_LEGACY_GPU_FIXTURE',
            new_compiler_readiness='NOT_ESTABLISHED',HS_DS_note='Functions/composition only; no WGSL hull/domain entry stages'))
    allhashes=hashes|{x['source']['dxbc_sha256']for x in extra};assert len(allhashes)==30
    renderer_path=r/'artifacts/rust-migration192/render/shared-resources48/iridia-hold11/PHASE0_CONTRACT_INDEX.json'
    renderer=read(renderer_path)
    module_rows=[
        ('compiler','Original full-resource/slice identity; native2.1 descriptor scan/remap is development oracle only'),
        ('lower','R32_UINT x-only intermediate buffer image to exact bounded u32 storage, explicit OOB zero'),
        ('typed_buffer','Explicit RawUintX/Float4 first/count/stride/source-size view; no padded source view'),
        ('draw','Actual BaseInstance uniform and source InstanceIndex arithmetic; no constant-zero replacement'),
        ('integer','32-bit signedness bitcasts and distinct logical/arithmetic shifts; unchanged float math'),
        ('topology','PointSize removal only under exact triangle-list constant-one/write-only contract'),
        ('link','Original varying semantics/types/interpolation; missing VS Flat copied only from proved PS; paired cache key'),
        ('null_srv','Per-profile accepted original NULL dimensions/formats/query/load/sample behavior; never infer from missing asset'),
        ('display_storage','Exact source LUT UAV storage-view format adaptation'),
        ('display_apply_registers','Exact accepted display register/bit transport; masks and packed values preserved'),
        ('fluid_storage','Fixed source fluid buffers/storage image contracts and exact bounds'),
        ('fluid_registers','Source float/integer private register bit transport and fixed compute domain'),
        ('standard_rock_relational','Profile-specific IEEE f32 IsNan representation'),
        ('standard_rock_unit_ir','Owned UNIT and UNOBSERVED/sourceNULL specialization under exact source predicates'),
        ('standard_rock_instance','Named original instance/frame/owner witness; reuses UNIT profile, no new original program'),
        ('water','Explicit base Water light/NULL/caller domains'),
        ('water_waves','Strict historical isolated source NULL image/buffer contract'),
        ('water_mixed','Separate controlled mixed160 source witness/configuration, real typed views and NULL provenance'),
        ('light_grid_selection','Current selected unit-only/no-waypoint light selection; not old reference fixture lighting'),
        ('terrain_tokens','Authenticated original Terrain token parser/typed graph; fixed selected four-stage source identities'),
        ('terrain_compose','Original VS/HS/DS-node composition; explicit rawVB/IB/domain/draw ABI, no guessed tessellator cycle'),
        ('terrain_compute','Same numeric projection into21-float SO/compute diagnostic output; own bounded domain'),
        ('terrain_pixel','Source-bound full original Terrain PS resources and exact NULL/UNOBSERVED requirements'),
        ('terrain_fixture','Historical Native08 exact bank; no current-world or arbitrary source-bank authority'),
        ('terrain_scene','Current source/frame/bank/mixed160 owner capability and full PS identity/link/cache'),
        ('image_coordinate_types','Frontend-only missing integer coordinate type declarations; caller lowered bytes/hashes unchanged'),
        ('isnan','Shared exact exponent/mantissa f32 bit predicate; NaN literal validation remains distinct'),
        ('reflection','Stage/layout/minimum-size/resource-use metadata; a minimum is not an actual bound CB size'),
        ('source_attestation','Known-final instruction hash/provenance checks; no unprofiled runtime admission'),
        ('cache_wgsl','Joint-program validation of canonical accepted WGSL; no arbitrary cache-text acceptance'),
        ('cache','Original/compiler/pass/view/caller/link identity; atomic no-overwrite payload publication and replay checks'),
    ]
    # A frozen pre-rename worktree retains its original module identities.
    legacy_modules={'water_waves': 'water_waves26', 'light_grid_selection': 'grid26_selection', 'terrain_scene': 'terrain_scene40'}
    if all((w/f'crates/d2r-shader/src/{n}.rs').is_file() for n in legacy_modules.values()):
        module_rows=[(legacy_modules.get(n,n),d) for n,d in module_rows]
    transforms=[]
    for name,description in module_rows:
        p=w/f'crates/d2r-shader/src/{name}.rs';text=p.read_text()
        revisions=dict(re.findall(r'pub const (\w+): &str\s*=\s*"([^"]+)"',text))
        transforms.append(dict(module=name,description=description,source=pin(p),revisions=revisions,
                               migration_requirement='Re-express semantic contract through authored Iridia IR/API; do not reuse old compiler identity'))
    corpus_path=r/'artifacts/rust-migration192/shader/corpus42/inventory.json';corpus=read(corpus_path)
    resourcepins=[]
    for x in corpus['resources']:
        p=Path(x['source']);assert sha(p)==x['sha256']and p.stat().st_size==x['bytes'];resourcepins.append(pin(p))
    gpu_paths=[r/'artifacts/rust-migration192/render/dx12-reference45/RESULT08.json',
               r/'artifacts/rust-migration192/render/dx12-reference45/terrain40/FULL_RESULT03.json',
               r/'artifacts/rust-migration192/review/dx12-reference45/RESULT08-FULL-GPU-EVIDENCE.json']
    evidence=[b/'CONSTRUCTORS01.json',b/'CALLER_CONTRACTS01.json',b/'TRIAL_VERIFIED01.json',b/'TRIAL_FAILURES01.json',
              r/'docs/rust/IRIDIA_SHADER_MIGRATION_PLAN.md',r/'docs/rust/IRIDIA_LICENSE_DECISION.md',r/'docs/rust/SHADERS.md',
              r/'docs/rust/SHADER_VALIDATION.md',foliage_path,renderer_path,
              r/'artifacts/rust-migration192/render/shared-resources48/iridia-hold12/CHECKPOINT.json',*gpu_paths]
    oracle=r/'artifacts/macos-port187/source10/build/Release/vkd3d_shader10.dll'
    inventory=dict(schema='iridia54-phase0-baseline-v1',source_HEAD='69d9662d37f7758edb9a090470bf56f3f0d50b12',
        current_MAIN_HEAD_observed=subprocess.check_output(['git','rev-parse','HEAD'],cwd=r,text=True).strip(),
        historical_published_baseline=dict(programs=24,profile_stage_cases=28,preserved_not_silently_relabelled=True),
        current_constructor_inventory=dict(distinct_original_programs=24,profile_stage_cases=30,
            root_adoption_pending=True,discrepancy='Mixed35 adds2 caller stages beyond the earlier28 header; actual source exposes base/Waves26/Mixed Water plus base/UNIT Rock'),
        corpus_denominator=dict(**corpus['counts'],scope=corpus['scope'],inventory_sha256=sha(corpus_path),
                                named_resources_rehashed=len(resourcepins)),
        current_cases=current,separate_source_candidates=extra,extended_unique_original_programs=len(allhashes),
        separate_terrain_pixel_caller_profiles=[x for x in constructors['separate_terrain_constructors']if x['family']!='terrain-original-source'],
        foliage_provider_scope=dict(verified=foliage['verified'],remaining=foliage['remaining'],samplers=foliage['samplerContract']),
        renderer48=dict(profiles=renderer['profiles'],source48_GPU=False,scope=renderer['scope'],
                        gate='Core67CPU tests; latest source compiled but unexecuted; no actualGPU sharing/prewarm registry claim'),
        transforms=transforms,
        prior_GPU_reference=dict(Ice='Two original stages, same18 inputs,6217pixels,2HDR exact+C++ reference; depth write disabled',
            Terrain='Original4stages vs composedWGSL, same37 inputs,1816643pixels,HDR/normal/writtenD32 exact',
            qualification='Legacy compiler/original-native comparison only, not Iridia GPU acceptance; old tests02 lights/glows, not current no-waypoint world. No Metal/Bevy preparation proof.'),
        old_native_oracle=dict(**pin(oracle),use='Development/reference tests only, never invisible product fallback'),
        note_policy='All generic CPU outputs remain diagnostic. Typed views, UAV formats, CB extents, limits, NULL and stage/caller contracts must be explicit before prepared admission.',
        metadata_gaps=['Old failing/refused trial rows lack notes/interface/resources; fresh sampling13 run restores notes, declarations still require adapter inspect_source.',
            'Legacy reflected minimum CB sizes must not replace actual caller-bound extents.',
            'Foliage has no accepted authentic render/currentDepth/AO/quality/pass provider closure.',
            'Renderer48 CPU source/share proofs do not prove actual current GPU resource adoption.',
            'Not every old shader family has same-physical original/native raw GPU oracle; existing accepted images and host qualifications remain separate.',
            'Untracked display_register_bits_prototype.rs is excluded from admitted transformation list.',
            'No new compiler cache identity, stockNaga pipeline/device acceptance or Metal result is established here.'],
        source_fidelity_or_Iridia_readiness='NOT_GRANTED',GPU=False,references=[pin(p)for p in evidence],
        original_resource_refs=resourcepins,confidence='High for exact source/hash/case/evidence reconstruction; caller migration/GPU behavior remains unproved.')
    with(b/'BASELINE_INVENTORY01.json').open('x',encoding='utf-8')as f:json.dump(inventory,f,indent=2)
    print(json.dumps(dict(programs=24,current_profile_stages=30,extended_original_candidates=len(allhashes),
                         existing_transform_modules=len(transforms),all_named_resources_rehashed=len(resourcepins),
                         inventory_sha256=sha(b/'BASELINE_INVENTORY01.json')),indent=2))

if __name__=='__main__':main()
