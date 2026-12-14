//! CPU metadata fingerprint for the exact authored register-lowering report.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let bytes = std::fs::read(std::env::args().nth(1).ok_or("original SPIRV path")?)?;
    let (_, report) = d2r_shader::display_apply_registers::transform(&bytes)?;
    println!("{}", d2r_shader::sha256(&serde_json::to_vec(&report)?));
    Ok(())
}
