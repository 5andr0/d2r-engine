# Diagnostic45; preparation alone is not a GPU grant.
# Finite child/slot helper adapted from run-reviewed-sourcepass.ps1 at14b1cfae.
param([Parameter(Mandatory=$true)][string]$PlanFile)
$ErrorActionPreference='Stop'
$planPath=[IO.Path]::GetFullPath($PlanFile)
$plan=Get-Content -LiteralPath $planPath -Raw|ConvertFrom-Json
if($plan.stage -ne 'rust55_iridia_ice_same_physical_inputs' -or $plan.width -ne 1920 -or $plan.height -ne 1080 -or $plan.drawsPerPath -ne 1 -or $plan.readbacks -ne 6){throw 'Unsupported oracle45 plan'}
$repo=[IO.Path]::GetFullPath($plan.repository)
$output=[IO.Path]::GetFullPath($plan.output)
$logs=[IO.Path]::GetFullPath($plan.logs)
if((Test-Path -LiteralPath $output) -or (Test-Path -LiteralPath $logs)){throw 'Output exists; no automatic retry'}
foreach($file in $plan.files){
 if((Get-FileHash -LiteralPath $file.path -Algorithm SHA256).Hash.ToLowerInvariant() -ne $file.sha256){throw ('Frozen input changed: '+$file.path)}
}
if(Test-Path -LiteralPath (Join-Path $repo 'artifacts/native/render-priority.json')){throw 'Priority GPU job pending'}
New-Item -ItemType Directory -Path $logs|Out-Null
. (Join-Path $PSScriptRoot 'owned-process.ps1')
$slot=[IO.File]::Open((Join-Path $repo 'artifacts/native/render-slot.lock'),[IO.FileMode]::Open,[IO.FileAccess]::ReadWrite,[IO.FileShare]::ReadWrite)
$locked=$false
try{
 $slot.Lock(0,1); $locked=$true
 if(Test-Path -LiteralPath (Join-Path $repo 'artifacts/native/render-priority.json')){throw 'Priority GPU job pending after slot acquisition'}
 $gpuLog=Invoke-OwnedChild $plan.executable $plan.arguments $repo $logs 'gpu' ((Get-FileHash -LiteralPath $planPath -Algorithm SHA256).Hash) 90000 10000
 if(-not $gpuLog.terminalConfirmed -or -not $gpuLog.exitCodeVerified -or $gpuLog.timedOut -or $gpuLog.exit -ne 0 -or -not $gpuLog.outputDrained -or $gpuLog.primaryError){throw 'Bounded owned GPU child failed; preserve output and do not retry'}
}finally{
 if($null -ne $script:Owned -and $script:Owned.Started -and -not $script:Owned.TerminalConfirmed){Wait-OwnedTerminal 10000}
 if($locked){$slot.Unlock(0,1)}
 $slot.Dispose()
 [ordered]@{slotAcquired=$locked;slotReleased=$locked;childStarted=($null -ne $script:Owned -and $script:Owned.Started);childTerminalConfirmed=($null -ne $script:Owned -and $script:Owned.TerminalConfirmed);utc=[DateTime]::UtcNow.ToString('o')}|ConvertTo-Json|Set-Content (Join-Path $logs 'slot-release.json') -Encoding UTF8
}
$receipt=Get-Content -LiteralPath (Join-Path $output 'receipt.json') -Raw|ConvertFrom-Json
$comparison=Get-Content -LiteralPath (Join-Path $output 'comparison45.json') -Raw|ConvertFrom-Json
if($receipt.device -ne $plan.expectedAdapter -or $receipt.backend -ne 'Dx12' -or $receipt.errors -ne 0 -or -not $receipt.nonempty_finite_draw){throw 'Actual adapter/backend/validation mismatch'}
if($comparison.wgsl_compiler.kind -ne 'Fxc' -or $comparison.wgsl_compiler.loaded_module_sha256 -ne $plan.expectedFxcSHA256){throw 'Actual compiler module differs from frozen FXC'}
if(-not $comparison.same_physical_device -or -not $comparison.same_physical_queue -or -not $comparison.byte_exact_all -or $comparison.native_input_uploads -ne 0 -or $comparison.d3d12_validation_errors -ne 0){throw 'Shared-input exact comparison gate failed'}

if($comparison.shared_inputs.Count -ne 18 -or $comparison.original_vs_dxbc_sha256 -ne $plan.expectedOriginalVertexDXBCSHA256 -or $comparison.original_ps_dxbc_sha256 -ne $plan.expectedOriginalFragmentDXBCSHA256){throw 'Original18 physical input/source program gate failed'}
$provider=$receipt.shader_pair.provider
if($provider.schema -ne $plan.expectedCaseIdentity -or $provider.pair_sha256 -ne $plan.expectedCandidateSHA256 -or -not $provider.pre_device_exact_pair_hash_checked){throw 'Iridia55 exact new case/provider gate failed'}
if($receipt.shader_pair.vs_wgsl_sha256 -ne $plan.expectedVertexWGSLSHA256 -or $receipt.shader_pair.ps_wgsl_sha256 -ne $plan.expectedFragmentWGSLSHA256){throw 'Iridia55 candidate WGSL identity differs'}
if(-not $provider.CPU_contract.new_cache_identity -or $provider.CPU_contract.legacy_identity_constructed -or -not $provider.CPU_contract.exact_source_views_checked){throw 'Iridia55 pre-device contract did not pass'}
[ordered]@{gpuExit=0;exactComparison=$comparison.byte_exact_all;samePhysicalInputs=$true;noAutomaticRetry=$true;scope='Exact core-freeze06 Iridia Ice candidate vs original DXBC and independent C++ raw targets; no full Bevy/live-native-VB/VM/Metal'}|ConvertTo-Json|Set-Content (Join-Path $logs 'acceptance.json') -Encoding UTF8
