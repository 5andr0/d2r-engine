"""Sequential, resumable CPU diagnostic batches; never grants shader readiness."""
from __future__ import annotations
import argparse
import collections
import hashlib
import json
import os
from pathlib import Path
import subprocess
import time

VERSION='iridia54-bounded-jsonl-v1'
def sha(raw):return hashlib.sha256(raw).hexdigest()
def load(path):return json.loads(path.read_text(encoding='utf-8-sig'))
def atomic(path,value):
    tmp=path.with_suffix(path.suffix+'.partial')
    tmp.write_text(json.dumps(value,indent=2),encoding='utf-8');tmp.replace(path)
def child(command,stdout,stderr,timeout):
    started=time.monotonic()
    with stdout.open('wb')as out,stderr.open('wb')as err:
        p=subprocess.Popen(command,stdout=out,stderr=err,
                           creationflags=subprocess.CREATE_NO_WINDOW if os.name=='nt'else 0)
        timed_out=False
        try:p.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            timed_out=True;p.kill();p.wait()
    return dict(pid=p.pid,exit=p.returncode,timed_out=timed_out,seconds=round(time.monotonic()-started,3))

def summarize(rows,total,started):
    counts=collections.Counter(r['status']for r in rows.values())
    reached=sum(r.get('probe_row')is not None for r in rows.values())
    return dict(schema=VERSION,unique_terminal_records=len(rows),expected_unique_programs=total,
                probe_cases_reached=reached,unreached_cases=len(rows)-reached,
                status_counts=dict(counts),seconds_this_invocation=round(time.monotonic()-started,3),
                complete=len(rows)==total and reached==total,
                readiness='DIAGNOSTIC_ONLY_NOT_READY',GPU=False)

def main():
    ap=argparse.ArgumentParser(description=__doc__)
    ap.add_argument('--cases',type=Path,required=True);ap.add_argument('--probe',type=Path,required=True)
    ap.add_argument('--probe-arg',action='append',default=[])
    ap.add_argument('--pin',type=Path,action='append',default=[])
    ap.add_argument('--output',type=Path,required=True)
    ap.add_argument('--batch-size',type=int,default=32);ap.add_argument('--timeout',type=float,default=45)
    ap.add_argument('--retry-incomplete',action='store_true')
    a=ap.parse_args()
    if not 1<=a.batch_size<=64 or not 0<a.timeout<=60:raise ValueError('Bounded32-default/64max cases and60s maximum child')
    cases=load(a.cases)['cases'];bysha={c['sha256']:c for c in cases}
    if len(bysha)!=len(cases):raise ValueError('Duplicate original program identity')
    a.output.mkdir(parents=True,exist_ok=True)
    identity=dict(schema=VERSION,cases_sha256=sha(a.cases.read_bytes()),probe=str(a.probe.resolve()),
                  probe_sha256=sha(a.probe.read_bytes()),probe_args=a.probe_arg,
                  runner_sha256=sha(Path(__file__).read_bytes()),
                  evidence={str(p.resolve()):sha(p.read_bytes())for p in a.pin},
                  batch_size=a.batch_size,timeout_seconds=a.timeout,
                  readiness='DIAGNOSTIC_ONLY_NOT_READY')
    identity_path=a.output/'IDENTITY.json'
    if identity_path.exists()and load(identity_path)!=identity:raise ValueError('Resume identity mismatch: use a new output directory')
    if not identity_path.exists():atomic(identity_path,identity)
    results=a.output/'results.jsonl';done={}
    if results.exists():
        for line in results.read_text(encoding='utf-8').splitlines():
            row=json.loads(line)
            if row['case']['sha256']not in bysha:raise ValueError('Unknown resumed result')
            done[row['case']['sha256']]=row
    pending=[c for c in cases if c['sha256']not in done or(a.retry_incomplete and done[c['sha256']].get('probe_row')is None)]
    started=time.monotonic();batches=a.output/'batches';batches.mkdir(exist_ok=True)
    for offset in range(0,len(pending),a.batch_size):
        group=pending[offset:offset+a.batch_size];stem=group[0]['sha256'];folder=batches/stem
        attempt=0
        while folder.exists():attempt+=1;folder=batches/(stem+f'-retry{attempt}')
        folder.mkdir();request=folder/'cases.json';raw_results=folder/'probe-results.jsonl'
        atomic(request,dict(cases=group))
        command=[str(a.probe.resolve()),str(request.resolve()),str(raw_results.resolve()),*a.probe_arg]
        atomic(folder/'COMMAND.json',dict(command=command,identity_sha256=sha(identity_path.read_bytes())))
        execution=child(command,folder/'stdout.txt',folder/'stderr.txt',a.timeout)
        atomic(folder/'PROCESS.json',execution)
        got={};parse_errors=[]
        if raw_results.exists():
            for line_index,line in enumerate(raw_results.read_text(encoding='utf-8').splitlines()):
                try:
                    row=json.loads(line);case=row['case'];key=case['sha256']
                    expected=next((x for x in group if x['sha256']==key),None)
                    if expected is None or case!=expected or key in got:raise ValueError('Probe case identity/duplicate mismatch')
                    if not isinstance(row['result']['status'],str):raise ValueError('Missing diagnostic status')
                    got[key]=row
                except (ValueError,KeyError,TypeError)as error:
                    parse_errors.append(dict(line=line_index,error=str(error)))
        atomic(folder/'PARSE.json',dict(rows=len(got),errors=parse_errors))
        with results.open('a',encoding='utf-8')as stream:
            for case in group:
                probe=got.get(case['sha256'])
                status=probe['result']['status']if probe else('CHILD_TIMEOUT_NO_RESULT'if execution['timed_out']else'CHILD_EXIT_OR_PROTOCOL_NO_RESULT')
                row=dict(case=case,probe_row=probe,status=status,batch=folder.name,
                         process=execution,readiness='DIAGNOSTIC_ONLY_NOT_READY')
                stream.write(json.dumps(row)+'\n');done[case['sha256']]=row
            stream.flush()
        report=summarize(done,len(cases),started);atomic(a.output/'SUMMARY.json',report)
        print(json.dumps(report),flush=True)
    atomic(a.output/'SUMMARY.json',summarize(done,len(cases),started))

if __name__=='__main__':main()
