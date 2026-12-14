fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() != 2 {
        return Err("expected input.spv output.spv".into());
    }
    let source = std::fs::read(&args[0])?;
    let (output, report) = d2r_shader::isnan::lower_f32_isnan(&source)?;
    std::fs::write(&args[1], output)?;
    println!("{}", serde_json::to_string(&report)?);
    Ok(())
}
