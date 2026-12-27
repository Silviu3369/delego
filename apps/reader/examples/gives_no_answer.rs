//! A program that ends and says nothing, to stand in the reader's place in a test
//! (`tests/contained.rs`).

fn main() -> std::process::ExitCode {
    std::process::ExitCode::FAILURE
}
