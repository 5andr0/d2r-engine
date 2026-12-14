//! Exact, qualified original particle execution. Unknown operations fail closed.
pub mod bytecode;
pub mod context;
pub mod decal; // diablo D1 (monfx decal plan): legacy Decal renderer 112-byte record
pub mod decal_slots; // diablo D2 (monfx decal plan): decal texture namespaces and slot requests
pub mod decal_ecs; // Pack ECS decal definitions into 112-byte records.
pub mod events;
pub mod normal_bend;
pub mod packing;
pub mod playback;
pub mod pkb;
pub mod profile;
pub mod pvm;
mod schema;
#[cfg(test)]
mod test_inputs;
pub mod vm;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(pub String);
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Error {}
pub type Result<T> = std::result::Result<T, Error>;
pub(crate) fn fail<T>(why: &str) -> Result<T> {
    Err(Error(why.into()))
}
