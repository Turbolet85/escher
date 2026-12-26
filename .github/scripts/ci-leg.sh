#!/usr/bin/env bash
# The one definition of every linux CI leg: .github/workflows/ci.yml and the dev host both run
# `bash .github/scripts/ci-leg.sh <leg>` from the repository root. Each leg's merged output is
# written to target/ci-logs/<leg>.log (truncated at the leg's start) and the script exits with
# the leg command's own status.
set -euo pipefail

LEGS=(fmt clippy test ci-scripts embolden build msrv counter wasm doc audit a11y coverage stand-repeat fast wgpu-ci)
FAST_LEGS=(fmt clippy test ci-scripts embolden)
# The legs whose --workspace graph builds skia-bindings (`cargo tree --workspace -i skia-bindings`).
SKIA_LEGS=(clippy test build msrv doc coverage a11y)
SCRIPTS="$(dirname "$0")"

usage() {
    echo "usage: $0 <leg>" >&2
    echo "legs: ${LEGS[*]}" >&2
    exit 2
}

in_list() {
    local item="$1" l
    shift
    for l in "$@"; do
        [[ "$l" == "$item" ]] && return 0
    done
    return 1
}

# Points skia-bindings at its prebuilt archive, fetched once and verified against .github/skia-archives.toml.
# FORCE_SKIA_BINARIES_DOWNLOAD is not set: in a crates.io build it takes skia-bindings' git-hash branch, which
# finds no repository and falls through to a full source build.
use_verified_skia() {
    local url
    url="$(python3 "$SCRIPTS/skia_archive.py" "$(rustc -vV | sed -n 's/^host: //p')" target/skia-archives)" || return
    export SKIA_BINARIES_URL="$url"
}

run_leg() {
    if in_list "$1" "${SKIA_LEGS[@]}"; then
        use_verified_skia || return
    fi
    case "$1" in
    fmt) cargo fmt --all --check ;;
    clippy)
        # Upstream's own blitz-dom line beside the workspace's: its tests and benches, without text-transform-icu.
        cargo clippy --workspace --locked -- -D warnings &&
            cargo clippy -p blitz-dom --no-default-features --features svg,woff,accessibility,system-fonts,file-input,custom-widget --all-targets --locked -- -D warnings
        ;;
    test) cargo test --workspace --locked ;;
    ci-scripts) python3 -m unittest discover -s .github/scripts ;;
    # CI's macOS leg alone builds this feature; the dev host's witness of a paint change under it.
    embolden) cargo test -p blitz-tests --locked --no-fail-fast --features blitz-paint/font-embolden --test select_popup_painted ;;
    build) cargo build --workspace --locked ;;
    msrv) cargo +1.96 build --workspace --locked ;;
    counter) cargo build -p counter --locked ;;
    wasm)
        # examples/wasm_hello is a standalone workspace with no Cargo.lock, so it cannot take --locked.
        (cd examples/wasm_hello && cargo build --target wasm32-unknown-unknown) &&
            cargo build -p seven_guis --lib --target wasm32-unknown-unknown --no-default-features --features vello-gpu --locked &&
            cargo build -p todomvc --lib --target wasm32-unknown-unknown --no-default-features --features vello-gpu --locked
        ;;
    doc) cargo doc --workspace --no-deps --locked ;;
    audit) cargo deny --locked --workspace --all-features check advisories licenses ;;
    a11y) cargo test --workspace --locked --test accessibility_hidden --test accessibility_roles --test focusability_updates --test stand_keyboard --test stand_contrast --test stand_accessibility_ids --test accessibility_states --test accessibility_label --test accessibility_description --test accessibility_merged_states --test accessibility_active_descendant_unread --test inert_subtree --test select_interaction --test stand_act_select --test key_press_after_container_lost_its_box --test focus_fixup_unshown --test select_popup --test select_popup_painted --test stand_act_popup --test virtual_nodes_as_elements --test stand_circle_nodes --test stand_node_graph --test stand_canvas_click --test stand_select_thumb_drag --test virtual_nodes_declared --test stand_wgpu_scene --test prefers_reduced_motion --test accessibility_bounds_and_virtual_nodes --test accessibility_aria_live_ranges_landmarks --test programmatic_focus_and_unfocused_keys --test stand_press_and_wheel ;;
    coverage)
        # keyboard_compat.rs is upstream's temporary keyboard-types 0.7/0.8 bridge in dioxus-native-dom,
        # excluded by filename until upstream retires it.
        mkdir -p target/coverage &&
            cargo llvm-cov --workspace --locked --ignore-filename-regex 'keyboard_compat\.rs$' --lcov --output-path target/coverage/lcov.info &&
            cargo llvm-cov report --workspace --locked --ignore-filename-regex 'keyboard_compat\.rs$' &&
            python3 "$SCRIPTS/coverage_floor.py" target/coverage/lcov.info packages/escher-driver=97 packages/dioxus-native-dom=83 packages/blitz-test-harness=90
        ;;
    stand-repeat)
        # The flakiness budget is zero failures: the first red command ends the leg, and nothing is retried.
        local f round stand=()
        for f in "$SCRIPTS"/../../tests/blitz-tests/tests/stand_*.rs; do
            stand+=(--test "$(basename "$f" .rs)")
        done
        # Explicit 0.2.0 witnesses outside the stand_ prefix.
        stand+=(--test inert_subtree --test accessibility_states --test scrolled_box_absolute_position
            --test hit_clipped_at_scrolling_box --test password_caret_click --test transformed_client_rect
            --test accessibility_active_descendant_unread --test virtual_clock_engine --test select_interaction
            --test text_extent --test visible_region_transformed --test hit_non_invertible_transform
            --test open_state --test checkable_change_event --test text_range_no_change_event
            --test select_popup --test select_popup_painted)
        for round in 1 2 3; do
            echo "stand-repeat: round $round of 3"
            cargo test -p blitz-tests --locked "${stand[@]}" || return
            cargo test -p seven_guis --locked --test cli_commands --test cli_flow --test host_binary --test host_log --test host_timer --test mcp_server --test mcp_log --test recording || return
        done
        echo "stand-repeat: 3 of 3 rounds green"
        ;;
    wgpu-ci)
        cargo test -p blitz-tests --locked --test harness_wgpu_cross_os -- --ignored --exact ci_provisioned_wgpu_adapter_renders_without_silent_skip &&
            cargo test -p blitz-tests --locked --test harness_wgpu_cross_os -- --ignored --exact ci_linux_software_adapter_lavapipe_strict
        ;;
    esac
}

is_leg() {
    local l
    for l in "${LEGS[@]}"; do
        [[ "$l" == "$1" ]] && return 0
    done
    return 1
}

[[ $# -eq 1 ]] && is_leg "$1" || usage
leg="$1"

if [[ "$leg" == fast ]]; then
    for l in "${FAST_LEGS[@]}"; do
        bash "$0" "$l"
    done
    # The dev host's owning call of the stale-hash sweep, after a green verdict: CI sets CI and sweeps nothing,
    # and the sweep's exit never reaches the leg's. Its keep runs build skia-bindings too, so they run under the
    # legs' SKIA_BINARIES_URL: a change of it re-runs skia-bindings' build script and rebuilds its dependents.
    if [[ -z "${CI:-}" ]]; then
        { use_verified_skia && python3 "$SCRIPTS/../../scripts/target-sweep.py" run; } || true
    fi
    exit 0
fi

export RUSTDOCFLAGS="-D warnings"
mkdir -p target/ci-logs
run_leg "$leg" 2>&1 | tee "target/ci-logs/$leg.log"
