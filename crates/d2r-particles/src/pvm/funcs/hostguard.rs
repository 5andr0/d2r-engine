//! Inherited reference values are not characterized current Source providers.
use crate::pvm::vm::{Ins,Run,VmError,VmResult};

pub(super) fn refuse(ins:&Ins,run:&Run,symbol:&str)->VmResult<()> {
    let pc=run.prog.instructions.iter().position(|i|std::ptr::eq(i,ins));
    let scope=run.layer.scopes().iter().position(|p|std::ptr::eq(*p,run.prog));
    let parent=run.context.map(|c|c.frame().parent())
        .or_else(||run.source.map(|s|s.owner().parent()));
    Err(VmError(format!("NeedInput: characterized current provider absent for {symbol}; layer{} {} scope={scope:?} PC={pc:?} lane={} app={:?} source={:?}",
        run.layer.id,run.layer.source_uid,run.lane,parent.map(|p|p.app()),parent.map(|p|p.source()))))
}

// Collect only between reset_evidence and take_evidence. A cohort can see zero calls.
#[cfg(test)]
std::thread_local! {
    static INVOCATIONS: std::cell::RefCell<Option<Vec<serde_json::Value>>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(crate) fn reset_evidence() {
    INVOCATIONS.set(Some(Vec::new()));
}

#[cfg(test)]
pub(crate) fn take_evidence() -> Vec<serde_json::Value> {
    INVOCATIONS
        .take()
        .expect("host callback capture was not started")
}

#[cfg(test)]
fn record_with(entry: impl FnOnce() -> serde_json::Value) {
    INVOCATIONS.with_borrow_mut(|capture| {
        let Some(entries) = capture else { return };
        assert!(
            entries.len() < 128,
            "bounded host callback evidence capacity"
        );
        entries.push(entry());
    });
}

#[cfg(test)]
pub(super) fn record(ins: &Ins, run: &Run, symbol: &str) {
    record_with(|| invocation(ins, run, symbol));
}

#[cfg(test)]
fn invocation(ins: &Ins, run: &Run, symbol: &str) -> serde_json::Value {
    let parent = run
        .context
        .map(|c| c.frame().parent())
        .or_else(|| run.source.map(|s| s.owner().parent()));
    let args:Vec<_>=(0..ins.o[3] as usize).map(|i|match run.arg(ins,i) {
        Ok(v)=>serde_json::json!({"descriptor":ins.extra.get(i*2+1),"bank":v.b,"width":v.n,"bits":v.l}),
        Err(e)=>serde_json::json!({"descriptor":ins.extra.get(i*2+1),"error":e.0}),
    }).collect();
    serde_json::json!({"symbol":symbol,"strict":run.context.is_some()||run.source.is_some(),
        "layer":run.layer.id,"source_uid":run.layer.source_uid,
        "scope_index":run.layer.scopes().iter().position(|p|std::ptr::eq(*p,run.prog)),
        "pc":run.prog.instructions.iter().position(|i|std::ptr::eq(i,ins)),"lane":run.lane,
        "effect_id":run.effect_id,"self_id":run.p.self_id,"return_descriptor":ins.o[4],"arguments":args,
        "app_generation":parent.map(|p|p.app().generation),"source_installation":parent.map(|p|p.source().installation),
        "source_resource":parent.map(|p|p.source().resource),"frame_sequence":run.context.map(|c|c.frame().clock().sequence)})
}

#[test]
fn callback_capture_is_opt_in_and_isolated() {
    let unrelated = || {
        for _ in 0..300 {
            record_with(|| panic!("unrequested callback evidence"));
        }
    };
    unrelated();
    reset_evidence();
    record_with(|| "first".into());
    std::thread::spawn(unrelated).join().unwrap();
    assert_eq!(take_evidence(), ["first"]);
    unrelated();
    reset_evidence();
    assert!(take_evidence().is_empty());
    reset_evidence();
    record_with(|| "second".into());
    assert_eq!(take_evidence(), ["second"]);
    unrelated();
}

#[test]
fn callback_capture_rejects_entry_129() {
    reset_evidence();
    for i in 0..128 {
        record_with(|| i.into());
    }
    let overflow = std::panic::catch_unwind(|| record_with(|| 128.into()));
    let entries = take_evidence();
    assert!(overflow.is_err());
    assert_eq!(entries.len(), 128);
    for (i, entry) in entries.iter().enumerate() {
        assert_eq!(entry.as_u64(), Some(i as u64));
    }
}
