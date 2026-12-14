# Diagnostic45; preparation alone is not a GPU grant.
# Finite child/slot helper adapted from run-reviewed-sourcepass.ps1 at14b1cfae.
param([Parameter(Mandatory=$true)][string]$PlanFile)
$ErrorActionPreference='Stop'
$planPath=[IO.Path]::GetFullPath($PlanFile)
$plan=Get-Content -LiteralPath $planPath -Raw|ConvertFrom-Json
if($plan.stage -ne 'rust45_shared_dx12_ice' -or $plan.width -ne 1920 -or $plan.height -ne 1080 -or $plan.drawsPerPath -ne 1 -or $plan.readbacks -ne 6){throw 'Unsupported oracle45 plan'}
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
$receipt=Get-Content -LiteralPath (Join-Path $output 'receipt.json') -Raw|ConvertFrom-Json
$comparison=Get-Content -LiteralPath (Join-Path $output 'comparison45.json') -Raw|ConvertFrom-Json
if($receipt.device -ne $plan.expectedAdapter -or $receipt.backend -ne 'Dx12' -or $receipt.errors -ne 0 -or -not $receipt.nonempty_finite_draw){throw 'Actual adapter/backend/validation mismatch'}
if($comparison.wgsl_compiler.kind -ne 'Fxc' -or $comparison.wgsl_compiler.loaded_module_sha256 -ne $plan.expectedFxcSHA256){throw 'Actual compiler module differs from frozen FXC'}
if(-not $comparison.same_physical_device -or -not $comparison.same_physical_queue -or -not $comparison.byte_exact_all -or $comparison.native_input_uploads -ne 0 -or $comparison.d3d12_validation_errors -ne 0){throw 'Shared-input exact comparison gate failed'}
[ordered]@{gpuExit=0;exactComparison=$comparison.byte_exact_all;samePhysicalInputs=$true;noAutomaticRetry=$true;scope='Retained qualified Ice fixture only; not full Bevy/live-native-VB/VM/Metal'}|ConvertTo-Json|Set-Content (Join-Path $logs 'acceptance.json') -Encoding UTF8
