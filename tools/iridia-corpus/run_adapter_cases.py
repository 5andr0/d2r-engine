"""Single-owner, resumable, bounded pure-Rust adapter diagnostic; never admission."""
import argparse
import collections
import json
from pathlib import Path
import time
from run_batches import atomic, child, load, sha

VERSION='iridia54-core-single-case-v2'

def main():
    ap=argparse.ArgumentParser(description=__doc__)
    for name in ['cases','probe','output']:ap.add_argument('--'+name,type=Path,required=True)
    ap.add_argument('--pin',type=Path,action='append',default=[])
    ap.add_argument('--timeout',type=float,default=10)
    ap.add_argument('--disk-budget-mib',type=int,default=512)
    a=ap.parse_args()
    if not 0<a.timeout<=60 or not 1<=a.disk_budget_mib<=1024:raise ValueError('Bounded child/disk budget required')
    cases=load(a.cases)['cases']; keys={c['sha256'] for c in cases}
    if len(keys)!=len(cases):raise ValueError('Duplicate source program')
    identity=dict(schema=VERSION,cases_sha256=sha(a.cases.read_bytes()),probe=str(a.probe.resolve()),
                  probe_sha256=sha(a.probe.read_bytes()),runner_sha256=sha(Path(__file__).read_bytes()),
                  helper_sha256=sha(Path(__file__).with_name('run_batches.py').read_bytes()),
                  pins={str(p.resolve()):sha(p.read_bytes())for p in a.pin},timeout_seconds=a.timeout,
                  disk_budget_bytes=a.disk_budget_mib*1024**2,readiness='DIAGNOSTIC_ONLY_NOT_READY')
    a.output.mkdir(parents=True,exist_ok=True)
    # A stale lock fails closed: inspect the preserved PID before manually recovering.
    lock=a.output/'WRITER_LOCK.json'
    with lock.open('x',encoding='utf-8')as f:
        import os
        json.dump(dict(pid=os.getpid(),identity=identity),f)
    try:
        ip=a.output/'IDENTITY.json'
        if ip.exists() and load(ip)!=identity:raise ValueError('Resume identity mismatch')
        if not ip.exists():atomic(ip,identity)
        result_path=a.output/'results.jsonl'; done={}
        if result_path.exists():
            for line in result_path.read_text().splitlines():
                r=json.loads(line);key=r['case']['sha256']
                if key not in keys or key in done:raise ValueError('Invalid resumed identity/duplicate')
                done[key]=r
        started=time.monotonic(); used=sum(p.stat().st_size for p in a.output.rglob('*')if p.is_file())
        for c in cases:
            key=c['sha256']
            if key in done:
                if done[key]['case']!=c:raise ValueError('Changed resumed source')
                continue
            stop_request=a.output/'STOP_REQUESTED.json'
            if stop_request.exists():
                atomic(a.output/'STOP_CHECKPOINT.json',dict(schema=VERSION,status='INCOMPLETE_STOP_REQUESTED',
                       terminal=len(done),expected=len(cases),complete=False,request_sha256=sha(stop_request.read_bytes()),
                       note='Current child completed and was recorded before this case boundary; no child killed'))
                print('Checkpointed requested stop at child boundary',flush=True)
                break
            if used>=identity['disk_budget_bytes']:raise RuntimeError('Diagnostic disk budget reached; preserve and report incomplete')
            folder=a.output/'cases'/key; folder.mkdir(parents=True,exist_ok=False)
            request=folder/'case.json';atomic(request,c); out=folder/'output'
            command=[str(a.probe.resolve()),str(request.resolve()),str(out.resolve())]
            atomic(folder/'COMMAND.json',dict(command=command,identity_sha256=sha(ip.read_bytes())))
            process=child(command,folder/'stdout.txt',folder/'stderr.txt',a.timeout)
            atomic(folder/'PROCESS.json',process)
            row=None;error=None; files=[]
            try:
                row=load(out/'result.json');source=row['source']
                expected=dict(path=c['path'],resource_sha256=c['resource_sha256'],resource_bytes=Path(c['source']).stat().st_size,
                              offset=c['offset'],byte_count=c['bytes'],dxbc_sha256=key,
                              stage=dict(vs='vertex',ps='fragment',cs='compute',hs='hull',ds='domain')[c['stage']])
                if source!=expected or row['schema']!='iridia50-core-corpus-case-v1' or row['gpu'] or row['native_compiler']:
                    raise ValueError('Core output identity/schema/prohibited backend mismatch')
                inventory=load(out/'source-inventory.json')
                if not isinstance(inventory,dict):raise ValueError('Missing metadata')
                if process['exit']!=0 or process['timed_out']:raise ValueError('Nonterminal successful protocol')
                for p in [out/'result.json',out/'source-inventory.json']:
                    files.append(dict(path=str(p.resolve()),bytes=p.stat().st_size,sha256=sha(p.read_bytes())))
                status=row['result']['status']
                if not isinstance(status,str):raise ValueError('Missing result status')
            except (OSError,ValueError,KeyError,TypeError)as e:
                error=str(e);status='CHILD_TIMEOUT_NO_RESULT'if process['timed_out']else'CHILD_EXIT_OR_PROTOCOL_NO_RESULT';row=None
            record=dict(case=c,status=status,probe_row=row,protocol_error=error,process=process,files=files,readiness='DIAGNOSTIC_ONLY_NOT_READY')
            with result_path.open('a',encoding='utf-8')as f:f.write(json.dumps(record)+'\n');f.flush()
            done[key]=record; used+=sum(p.stat().st_size for p in folder.rglob('*')if p.is_file())
            counts=dict(collections.Counter(r['status']for r in done.values()))
            summary=dict(schema=VERSION,expected=len(cases),terminal=len(done),reached=sum(r['probe_row']is not None for r in done.values()),
                         status_counts=counts,complete=len(done)==len(cases) and all(r['probe_row']is not None for r in done.values()),
                         seconds_this_invocation=round(time.monotonic()-started,3),diagnostic_files_bytes=used,
                         readiness='DIAGNOSTIC_ONLY_NOT_READY',gpu=False,native_compiler=False)
            atomic(a.output/'SUMMARY.json',summary)
            if len(done)%100==0 or len(done)==len(cases):print(json.dumps(summary),flush=True)
    finally:lock.unlink()

if __name__=='__main__':main()
