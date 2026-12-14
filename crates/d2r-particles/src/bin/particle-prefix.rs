//! Offline partial-prefix diagnostic; code42 means the explicit unsupported boundary.
use d2r_assets::source::{AssetSource, ExtractedFolder};
use d2r_particles::{
    Error, Result,
    context::{CurveContext, Frame, Registry},
    profile::{ICE_BOLT_PATH, IceBoltPrefix},
};
fn run() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.len() != 8
        || args[0] != "--extracted-root"
        || args[2] != "--explicit-context"
        || args[4] != "--curve-context"
        || args[5] != "direct-scalar-unbounded-no-cache"
        || args[6] != "--dt-bits"
    {
        return Err(Error("usage: particle-prefix --extracted-root PATH --explicit-context FILE --curve-context direct-scalar-unbounded-no-cache --dt-bits U32".into()));
    }
    let dt = f32::from_bits(args[7].parse::<u32>().map_err(|e| Error(e.to_string()))?);
    let mut source = ExtractedFolder::new(&args[1]).map_err(|e| Error(e.to_string()))?;
    let bytes = source
        .read(ICE_BOLT_PATH)
        .map_err(|e| Error(e.to_string()))?;
    let prefix = IceBoltPrefix::read(&bytes)?;
    let text = std::fs::read_to_string(&args[3]).map_err(|e| Error(e.to_string()))?;
    let (frame, owner) = Frame::parse_explicit(&text)?;
    let mut registry = Registry::default();
    let ticket = registry.publish(frame)?;
    let receipt = prefix.execute(
        dt,
        CurveContext {
            direct_scalar_no_cache: true,
            unbounded: true,
        },
        Some((&registry, ticket, owner)),
    )?;
    registry.revoke(ticket)?;
    println!(
        "{}",
        serde_json::to_string(&receipt).map_err(|e| Error(e.to_string()))?
    );
    Ok(())
}
fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::from(42),
        Err(e) => {
            eprintln!("{e}");
            std::process::ExitCode::FAILURE
        }
    }
}
