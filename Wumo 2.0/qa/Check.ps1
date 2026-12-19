#requires -Version 7.4
. "$PSScriptRoot/Rust.ps1"
rustc -vV
cargo -V
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --workspace --release --locked
cargo test -p wumo-render --locked --release large_binary_and_ascii_with_equal_lengths -- --ignored --nocapture
cargo test -p wumo-render --locked --release tests::containers::limits:: -- --ignored --nocapture --test-threads=1
cargo build -p wumo-preview --release --locked --example stalled_render --example invalid_render
cargo test -p wumo-preview --locked invalid_worker_frame_recovers -- --ignored --nocapture
cargo test -p wumo-preview --locked stalled_tree_recovers -- --ignored --nocapture
cargo test -p wumo-preview --locked pause_stops_tree_and_defers_only_latest_frame -- --ignored --nocapture
cargo test -p wumo-preview --locked idle_releases_worker_and_reopens_changed_path -- --ignored --nocapture
cargo test -p wumo-preview --locked constrained_render_and_slow_input -- --ignored --nocapture
cargo test -p wumo-preview --locked denied_job_never_reads_the_model -- --ignored --nocapture
cargo test -p wumo-preview --locked stream_length_mismatch_discards_frame -- --ignored --nocapture
cargo test -p wumo-preview --locked early_denial_retains_the_worker_error -- --ignored --nocapture
cargo test -p wumo-preview --locked cad_without_module_refuses_before_upload -- --ignored --nocapture
cargo test -p wumo-preview --locked hold_worker_lifecycle -- --ignored --nocapture
cargo test -p wumo-preview --locked release_during_hold_upload -- --ignored --nocapture
cargo test -p wumo-win --locked parent_exit_during_upload -- --ignored --nocapture
