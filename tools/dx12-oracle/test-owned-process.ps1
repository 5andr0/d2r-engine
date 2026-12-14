# CPU-only subprocess controls; never starts the shader oracle or a GPU API.
param([Parameter(Mandatory=$true)][string]$Output)
$ErrorActionPreference='Stop'
if(Test-Path -LiteralPath $Output){throw 'Preserve existing control output'}
New-Item -ItemType Directory -Path $Output|Out-Null
. (Join-Path $PSScriptRoot 'owned-process.ps1')
$shell=(Get-Command powershell.exe).Source
$rows=@()
foreach($case in @('normal','nonzero','timeout','unconfirmed-kill')){
 $logs=Join-Path $Output $case;New-Item -ItemType Directory -Path $logs|Out-Null
 $lockPath=Join-Path $logs 'cpu-slot.lock'
 $slot=[IO.File]::Open($lockPath,[IO.FileMode]::CreateNew,[IO.FileAccess]::ReadWrite,[IO.FileShare]::ReadWrite)
 $slot.SetLength(1);$slot.Lock(0,1)
 $script:ObservedHeld=$false
 try{
  if($case -eq 'unconfirmed-kill'){
   $observer={
    $probe=[IO.File]::Open($lockPath,[IO.FileMode]::Open,[IO.FileAccess]::ReadWrite,[IO.FileShare]::ReadWrite)
    try{try{$probe.Lock(0,1);$probe.Unlock(0,1)}catch{$script:ObservedHeld=$true}}finally{$probe.Dispose()}
   }
   $result=Invoke-OwnedChild $shell @('-NoProfile','-Command','Start-Sleep -Seconds 2') $PSScriptRoot $logs $case 'CPU_CONTROL' 100 100 {param($p)throw 'Injected owned kill denial, CPU control only'} $observer
  }else{
   $command=if($case -eq 'normal'){'exit 0'}elseif($case -eq 'nonzero'){'exit 7'}else{'Start-Sleep -Seconds 30'}
   $deadline=if($case -eq 'timeout'){100}else{5000}
   $result=Invoke-OwnedChild $shell @('-NoProfile','-Command',$command) $PSScriptRoot $logs $case 'CPU_CONTROL' $deadline 5000
  }
  if(-not $result.terminalConfirmed -or -not $result.exitCodeVerified -or -not $result.outputDrained){throw 'CPU child missing terminal/exit/output proof'}
  if($case -eq 'normal' -and ($result.exit -ne 0 -or $result.timedOut)){throw 'Normal child failed'}
  if($case -eq 'nonzero' -and $result.exit -ne 7){throw 'Nonzero child exit lost'}
  if($case -eq 'timeout' -and (-not $result.timedOut -or -not $result.killRequested)){throw 'Timeout kill/terminal proof lost'}
  if($case -eq 'unconfirmed-kill' -and (-not $result.terminationDeferred -or -not $result.timedOut -or -not $script:ObservedHeld -or -not $result.killError)){throw 'Unconfirmed termination did not retain lock/error until terminal'}
  $rows+=([ordered]@{case=$case;process=$result;slotHeldDuringUnconfirmed=$script:ObservedHeld;passed=$true;GPUcreated=$false})
 }finally{
  if($null -ne $script:Owned -and $script:Owned.Started -and -not $script:Owned.TerminalConfirmed){Wait-OwnedTerminal 5000}
  $slot.Unlock(0,1);$slot.Dispose()
 }
}
$rows|ConvertTo-Json -Depth 8|Set-Content -LiteralPath (Join-Path $Output 'RESULT.json') -Encoding UTF8
Write-Host 'Four owned-process CPU controls passed; no GPU.'
