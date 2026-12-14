"""Freeze the retained trial / sampling51 diagnostic comparison, without admission."""
from pathlib import Path
import collections
import json
from run_batches import load, atomic, sha

MAIN=(lambda r: Path((r/'.git').read_text().split(':', 1)[1].strip()).parents[2] if (r/'.git').is_file() else r)(Path(__file__).resolve().parents[2])  # main checkout
B=MAIN/'artifacts/rust-migration192/iridia50/baseline54'
OLD=MAIN/'artifacts/research/iridia-eval-20261109/results.jsonl'
NEW=B/'regression-sampling51-run01/results.jsonl'

def main():
    old={r['case']['sha256']:r for r in map(json.loads,OLD.read_text().splitlines())}
    new={r['case']['sha256']:r for r in map(json.loads,NEW.read_text().splitlines())}
    assert old.keys()==new.keys() and len(new)==6938
    stable=[]; repaired=[]; changed=[]
    for key,a in old.items():
        b=new[key]; assert a['case']==b['case']
        if a['result']['status']=='WGSL_CPU_VALID':
            (stable if a['result']['wgsl_sha256']==b['probe_row']['result'].get('wgsl_sha256') else changed).append(key)
        elif b['status']=='WGSL_CPU_VALID':
            sites=b['probe_row']['report']['repaired']
            assert all(s['original_f32_bits']==0 for s in sites)
            repaired.append(dict(case=b['case'],before=a['result'],repairs=sites))
    constructors=load(B/'CONSTRUCTORS01.json')['registered_constructor_cases']
    joined=[dict(profile=c['source']['identity'],stage=c['source']['stage'],sha256=c['source']['dxbc_sha256'],
                 status=new[c['source']['dxbc_sha256']]['status']) for c in constructors]
    notes=collections.Counter(n for r in new.values() for n in r['probe_row'].get('notes',[]))
    result=dict(schema='iridia54-sampling-regression-comparison-v1',scope='162 named installed resources /6938 unique original containers',
                status_counts=dict(collections.Counter(r['status'] for r in new.values())),
                old_passing_unchanged=len(stable),old_passing_changed=changed,repaired_programs=len(repaired),
                repair_sites=sum(len(r['repairs'])for r in repaired),
                note_programs=sum(bool(r['probe_row'].get('notes'))for r in new.values()),notes=dict(notes),
                current_profile_stage_cases=joined,current_distinct_programs=len({r['sha256']for r in joined}),
                source_evidenced_positive_zero_repairs=repaired,
                child_timeouts=sum(r['process']['timed_out']for r in new.values()),
                max_child_seconds=max(r['process']['seconds']for r in new.values()),
                run_summary=load(NEW.parent/'SUMMARY.json'),
                evidence=[dict(path=str(p),bytes=p.stat().st_size,sha256=sha(p.read_bytes()))for p in
                          [OLD,NEW,B/'RUN_PLAN01.json',B/'BASELINE_INVENTORY01.json',B/'CONSTRUCTORS01.json',NEW.parent/'IDENTITY.json',NEW.parent/'SUMMARY.json']],
                confidence='Exact hash joins and complete diagnostic outputs; no semantic or device proof',
                invalidations=['Historical24/28 remains distinct from current30/24 constructor evidence',
                               'CPU-valid WGSL does not establish resource/caller contract readiness',
                               'HS/DS functions need explicit terrain composition, not generic WGSL stage emission'],
                readiness='DIAGNOSTIC_ONLY_NOT_READY',gpu=False,native_compiler=False)
    assert len(stable)==6706 and not changed and len(repaired)==230
    atomic(B/'SAMPLING_REGRESSION01.json',result)
    print(json.dumps({k:v for k,v in result.items()if k in ['status_counts','old_passing_unchanged','repaired_programs','repair_sites','note_programs']}))

if __name__=='__main__':main()
