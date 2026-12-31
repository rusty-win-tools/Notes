// Keep the classic modules together: their crate-relative imports refer to each other.
#[path = r"..\..\..\src\library.rs"]
pub mod library;
#[path = r"..\..\..\src\store.rs"]
pub mod store;
#[path = r"..\..\..\src\transfer.rs"]
pub mod transfer;
