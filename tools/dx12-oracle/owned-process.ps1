# Authored development launcher helper. No shader conversion or GPU API.
# Every wait is bounded. If termination cannot be confirmed after the cleanup
# window, the caller remains alive holding its slot and monitors THIS process;
# it must not unwind/release ownership merely because Kill or Wait threw.
$script:Owned=$null
function Save-Owned([string]$Path,[object]$Value){
 try{$Value|ConvertTo-Json -Depth 8|Set-Content -LiteralPath $Path -Encoding UTF8}
 catch{Write-Host ('ORACLE55_RECEIPT_WRITE_FAILED: '+$_.Exception.Message)}
}
function Wait-OwnedTerminal([int]$CleanupMs=10000,[scriptblock]$Kill=$null,[scriptblock]$OnUnconfirmed=$null){
 $state=$script:Owned
 if($null -eq $state -or -not $state.Started -or $state.TerminalConfirmed){return}
 if($null -eq $Kill){$Kill={param($OwnedProcess) $OwnedProcess.Kill()}}
 # Process.Handle was acquired at Start and the SAME Process remains retained.
 # There is no Get-Process/PID lookup or killing a possibly reused PID.
 try{& $Kill $state.Process;$state.KillRequested=$true}
 catch{$state.KillError=$_.Exception.Message}
 try{$state.TerminalConfirmed=$state.Process.WaitForExit($CleanupMs)}
 catch{$state.WaitError=$_.Exception.Message}
 if(-not $state.TerminalConfirmed){
  $state.TerminationDeferred=$true
  Save-Owned (Join-Path $state.Logs ($state.Label+'-termination-unconfirmed.json')) ([ordered]@{pid=$state.Pid;ownedHandle=$state.Handle;cleanupMs=$CleanupMs;terminalConfirmed=$false;slotMustRemainHeld=$true;killError=$state.KillError;waitError=$state.WaitError})
  Write-Host ('ORACLE55_TERMINATION_UNCONFIRMED; retaining slot and owned process handle for PID '+$state.Pid)
  if($null -ne $OnUnconfirmed){try{& $OnUnconfirmed}catch{Write-Host ('ORACLE55_OBSERVER_ERROR: '+$_.Exception.Message)}}
  $ticks=0
  while(-not $state.TerminalConfirmed){
   try{$state.TerminalConfirmed=$state.Process.WaitForExit(1000)}
   catch{$state.WaitError=$_.Exception.Message;[Threading.Thread]::Sleep(1000)}
   $ticks++
   if($ticks%30 -eq 0){Write-Host ('ORACLE55_SLOT_STILL_HELD; termination unconfirmed PID '+$state.Pid)}
  }
 }
 Save-Owned (Join-Path $state.Logs ($state.Label+'-terminal.json')) ([ordered]@{pid=$state.Pid;ownedHandle=$state.Handle;terminalConfirmed=$true;terminationDeferred=$state.TerminationDeferred;killRequested=$state.KillRequested;killError=$state.KillError;waitError=$state.WaitError;utc=[DateTime]::UtcNow.ToString('o')})
}
function Read-OwnedStream($Task,$Stream,[int]$DrainMs){
 try{if($Task.Wait($DrainMs)){return [pscustomobject]@{complete=$true;text=$Task.Result;error=$null}}}
 catch{return [pscustomobject]@{complete=$false;text='';error=$_.Exception.Message}}
 try{$Stream.Close()}catch{}
 return [pscustomobject]@{complete=$false;text='';error='Bounded output drain timeout after confirmed child terminal state'}
}
function Invoke-OwnedChild(
 [string]$Executable,[object[]]$Arguments,[string]$WorkingDirectory,
 [string]$Logs,[string]$Label,[string]$PlanSHA,[int]$TimeoutMs,
 [int]$CleanupMs=10000,[scriptblock]$Kill=$null,[scriptblock]$OnUnconfirmed=$null
){
 if($Label -notmatch '^[a-zA-Z0-9_-]+$' -or $TimeoutMs -le 0 -or $CleanupMs -le 0){throw 'Invalid owned process limits/label'}
 $quoted=@($Arguments|ForEach-Object{if(([string]$_).Contains('"') -or ([string]$_).Contains("`n") -or ([string]$_).Contains("`r")){throw 'Unsupported argument quoting'};'"'+([string]$_)+'"'})
 $start=New-Object Diagnostics.ProcessStartInfo
 $start.FileName=[IO.Path]::GetFullPath($Executable);$start.Arguments=$quoted -join ' '
 $start.WorkingDirectory=$WorkingDirectory;$start.UseShellExecute=$false;$start.CreateNoWindow=$true
 $start.RedirectStandardOutput=$true;$start.RedirectStandardError=$true
 $process=New-Object Diagnostics.Process;$process.StartInfo=$start
 $state=[pscustomobject]@{Process=$process;Started=$false;TerminalConfirmed=$false;TerminationDeferred=$false;KillRequested=$false;KillError=$null;WaitError=$null;Logs=$Logs;Label=$Label;Pid=$null;Handle=$null}
 $script:Owned=$state;$watch=[Diagnostics.Stopwatch]::StartNew();$timedOut=$false;$primary=$null
 try{
  if(-not $process.Start()){throw 'Owned child failed to start'}
  $state.Started=$true;$state.Handle=$process.Handle.ToInt64();$state.Pid=$process.Id
  Save-Owned (Join-Path $Logs ($Label+'-launch.json')) ([ordered]@{pid=$state.Pid;ownedHandle=$state.Handle;planSHA256=$PlanSHA;startedUtc=[DateTime]::UtcNow.ToString('o');role=$Label})
  $stdout=$process.StandardOutput.ReadToEndAsync();$stderr=$process.StandardError.ReadToEndAsync()
  $state.TerminalConfirmed=$process.WaitForExit($TimeoutMs);$timedOut=-not $state.TerminalConfirmed
 }catch{$primary=$_.Exception.Message}
 finally{
  if($state.Started -and -not $state.TerminalConfirmed){Wait-OwnedTerminal $CleanupMs $Kill $OnUnconfirmed}
 }
 if(-not $state.Started){$process.Dispose();throw $primary}
 if(-not $state.TerminalConfirmed){throw 'Internal owned-process invariant: do not release slot'}
 # A successful wait is handle-based terminal proof, independent of ExitCode IO.
 Save-Owned (Join-Path $Logs ($Label+'-terminal.json')) ([ordered]@{pid=$state.Pid;ownedHandle=$state.Handle;terminalConfirmed=$true;terminationDeferred=$state.TerminationDeferred;timedOut=$timedOut;killRequested=$state.KillRequested;killError=$state.KillError;waitError=$state.WaitError;utc=[DateTime]::UtcNow.ToString('o')})
 $out=Read-OwnedStream $stdout $process.StandardOutput 5000
 $err=Read-OwnedStream $stderr $process.StandardError 5000
 [IO.File]::WriteAllText((Join-Path $Logs ($Label+'-stdout.txt')),$out.text)
 [IO.File]::WriteAllText((Join-Path $Logs ($Label+'-stderr.txt')),$err.text)
 $exit=$null;$verified=$false
 try{$exit=$process.ExitCode;$verified=$true}catch{$primary=$_.Exception.Message}
 $result=[pscustomobject]@{pid=$state.Pid;ownedHandle=$state.Handle;exit=$exit;exitCodeVerified=$verified;terminalConfirmed=$state.TerminalConfirmed;timedOut=$timedOut;terminationDeferred=$state.TerminationDeferred;killRequested=$state.KillRequested;killError=$state.KillError;waitError=$state.WaitError;outputDrained=($out.complete -and $err.complete);primaryError=$primary;stdoutError=$out.error;stderrError=$err.error;elapsedSeconds=$watch.Elapsed.TotalSeconds}
 Save-Owned (Join-Path $Logs ($Label+'-process.json')) $result
 $process.Dispose()
 return $result
}
