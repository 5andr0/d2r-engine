# Diagnostic45; preparation alone is not a GPU grant.
# Finite child/slot helper adapted from run-reviewed-sourcepass.ps1 at14b1cfae.
param([Parameter(Mandatory=$true)][string]$PlanFile)
$ErrorActionPreference='Stop'
$planPath=[IO.Path]::GetFullPath($PlanFile)
$plan=Get-Content -LiteralPath $planPath -Raw|ConvertFrom-Json
if($plan.stage -ne 'rust45_terrain40_full_original_material_raster' -or $plan.width -ne 1920 -or $plan.height -ne 1080 -or $plan.nativeDraws -ne 3 -or $plan.readbacks -ne 14){throw 'Unsupported oracle45 plan'}
$repo=[IO.Path]::GetFullPath($plan.repository)
$output=[IO.Path]::GetFullPath($plan.output)
$logs=[IO.Path]::GetFullPath($plan.logs)
if((Test-Path -LiteralPath $output) -or (Test-Path -LiteralPath $logs)){throw 'Output exists; no automatic retry'}
foreach($file in $plan.files){
 if((Get-FileHash -LiteralPath $file.path -Algorithm SHA256).Hash.ToLowerInvariant() -ne $file.sha256){throw ('Frozen input changed: '+$file.path)}
}
if(Test-Path -LiteralPath (Join-Path $repo 'artifacts/native/render-priority.json')){throw 'Priority GPU job pending'}
New-Item -ItemType Directory -Path $logs|Out-Null
function Invoke-FiniteChild([string]$executable,[object[]]$arguments,[string]$label,[int]$timeout){
    $quoted=@($arguments|ForEach-Object {if(([string]$_).Contains('"') -or ([string]$_).Contains("`n") -or ([string]$_).Contains("`r")){throw 'Unsupported argument quoting.'};'"'+([string]$_)+'"'})
    $start=New-Object Diagnostics.ProcessStartInfo
    $start.FileName=[IO.Path]::GetFullPath($executable)
    $start.Arguments=$quoted -join ' '
    $start.WorkingDirectory=$repo
    $start.UseShellExecute=$false
    $start.CreateNoWindow=$true
    $start.RedirectStandardOutput=$true
    $start.RedirectStandardError=$true
    $process=New-Object Diagnostics.Process
    $process.StartInfo=$start
    $watch=[Diagnostics.Stopwatch]::StartNew()
    if(-not $process.Start()){throw 'Child failed to start.'}
    $handle=$process.Handle
    [ordered]@{pid=$process.Id;planSHA256=(Get-FileHash -LiteralPath $planPath -Algorithm SHA256).Hash;startedUtc=[DateTime]::UtcNow.ToString('o');role=$label} | ConvertTo-Json | Set-Content (Join-Path $logs ($label+'-launch.json')) -Encoding UTF8
    $stdout=$process.StandardOutput.ReadToEndAsync()
    $stderr=$process.StandardError.ReadToEndAsync()
    $timedOut=-not $process.WaitForExit($timeout)
    if($timedOut){$process.Kill();$process.WaitForExit()}
    $outText=$stdout.Result
    $errText=$stderr.Result
    [IO.File]::WriteAllText((Join-Path $logs ($label+'-stdout.txt')),$outText)
    [IO.File]::WriteAllText((Join-Path $logs ($label+'-stderr.txt')),$errText)
    $result=[ordered]@{pid=$process.Id;exit=$process.ExitCode;exitCodeVerified=$true;timedOut=$timedOut;elapsedSeconds=$watch.Elapsed.TotalSeconds}
    $result|ConvertTo-Json|Set-Content (Join-Path $logs ($label+'-process.json')) -Encoding UTF8
    if($timedOut -or $process.ExitCode){throw ('Bounded '+$label+' failed; preserve all output and do not retry.')}
    return ($outText+"`n"+$errText)
}
$slot=[IO.File]::Open((Join-Path $repo 'artifacts/native/render-slot.lock'),[IO.FileMode]::Open,[IO.FileAccess]::ReadWrite,[IO.FileShare]::ReadWrite)
$locked=$false
try{
 $slot.Lock(0,1); $locked=$true
 if(Test-Path -LiteralPath (Join-Path $repo 'artifacts/native/render-priority.json')){throw 'Priority GPU job pending after slot acquisition'}
 $gpuLog=Invoke-FiniteChild $plan.executable $plan.arguments 'gpu' 90000
}finally{
 if($locked){$slot.Unlock(0,1)}
 $slot.Dispose()
 [ordered]@{slotAcquired=$locked;slotReleased=$locked;utc=[DateTime]::UtcNow.ToString('o')}|ConvertTo-Json|Set-Content (Join-Path $logs 'slot-release.json') -Encoding UTF8
}
$prefix=Get-Content -LiteralPath (Join-Path $output 'prefix-comparison.json') -Raw|ConvertFrom-Json
$receipt=Get-Content -LiteralPath (Join-Path $output 'full-comparison.json') -Raw|ConvertFrom-Json
$upload=Get-Content -LiteralPath (Join-Path $output 'full-source-upload-audit.json') -Raw|ConvertFrom-Json
$native=Get-Content -LiteralPath (Join-Path $output 'native-full-receipt.json') -Raw|ConvertFrom-Json
$validation=Get-Content -LiteralPath (Join-Path $output 'all-D3D12-validation.json') -Raw|ConvertFrom-Json
$compiler=Get-Content -LiteralPath (Join-Path $output 'domain-probe-compile.json') -Raw|ConvertFrom-Json
if($receipt.device -ne $plan.expectedAdapter -or $receipt.backend -ne 'Dx12'){throw 'Actual Terrain full device/backend differs from plan'}
if($compiler.loaded_module_sha256 -ne $plan.expectedFxcSHA256 -or $compiler.reflection.control_points -ne 3){throw 'Actual authored observational probe/compiler interface differs from plan'}
if($compiler.bytecode_sha256 -ne $plan.expectedObservationalProbeSHA256 -or -not $compiler.pre_device_bytecode_hash_checked){throw 'Actual observational probe DXBC differs from exact reviewed plan'}
if(-not $prefix.same_physical_original_inputs -or -not $prefix.domain_rawbits_from_current_device -or $prefix.historical_cycle_used -or -not $prefix.byte_exact_finite_gate -or $prefix.native.errors -ne 0){throw 'Terrain original prefix precondition failed'}
if(-not $receipt.same_process_device_queue_and_original_input_allocations -or -not $receipt.result.byte_exact_meaningful_finite_gate -or -not $upload.byte_exact_all -or $upload.mip_count -ne 59 -or $native.shared_inputs.Count -ne 37 -or $native.validation_errors -ne 0 -or $validation.errors -ne 0 -or $receipt.wgpu_errors.Count -ne 0){throw 'Terrain full exact shader/input/raster gate failed; preserve outputs'}
[ordered]@{gpuExit=0;exactFullComparison=$true;currentDeviceDomainObserved=$true;sourceResources=37;sourceMips=59;noAutomaticRetry=$true;fullOriginalPSExecuted=$true;BevyPrepareProved=$false;scope='One genuine Terrain40 1849patch full material diagnostic with matched SourceBank45 samplers/pass; no native-game sampler recovery or universal ordering'}|ConvertTo-Json|Set-Content (Join-Path $logs 'acceptance.json') -Encoding UTF8
