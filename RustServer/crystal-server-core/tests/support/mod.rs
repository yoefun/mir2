use std::path::PathBuf;

/// Explicit overrides must match the golden reference. Never silently skip a fixture.
pub fn jev_root() -> PathBuf {
    std::env::var_os("JEV_ROOT").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/jev"),
        PathBuf::from,
    )
}
