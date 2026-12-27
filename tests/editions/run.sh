#!/usr/bin/env bash
# Build and run every case against `refield`, as Rust 2021 and Rust 2024
# crates. What a case checks is described at its top. Rust 2021 callers are
# also covered by `cargo test`; Rust 2024 callers and the lint and span
# diagnostics only here.
set -u
cd "$(dirname "$0")"
cases=(
  source_borrows
  attributed_fields
  user_blocks
  temporaries
  evaluation_order
  types_and_moves
  control_flow
  lints
  field_diagnostics
  post_value
  source_diagnostics
  target_diagnostics
  invalid_attributes
  keyword_names
  for_entries
  other_edition
)
# `cfg case expected`: each must fail to compile with diagnostics containing
# every ` && `-separated part of `expected` (spans as `file:line:column`), and
# none of the parts written as `!part`.
negatives=(
  "attributed lints help: if this is intentional, prefix it with an underscore && unnecessary parentheses && unused return value of \`must_use\` && lints.rs:69:86 && !originates in the macro"
  "field_allow lints unused variable: \`unused\`"
  "field_expect lints this lint expectation is unfulfilled"
  "source_field lints use of deprecated field \`OldSourceField::a\`"
  "all_written lints use of deprecated function \`old_raw\`"
  "deprecated_target lints use of deprecated function \`old_raw\`"
  "fields post_value a value source cannot follow written fields"
  "dereference post_value a value source cannot follow written fields"
  "misplaced post_value \`source..\` must be the first entry in the body"
  "unknown field_diagnostics error[E0560] && field_diagnostics.rs:21:38"
  "duplicate field_diagnostics error[E0062] && field_diagnostics.rs:23:44"
  "wrong_type field_diagnostics error[E0308] && field_diagnostics.rs:25:41"
  "malformed field_diagnostics error[E0805] && field_diagnostics.rs:33:11"
  "no_default field_diagnostics \`a\` declares no default for \`_\` to take && field_diagnostics.rs:38:41 && !error[E"
  "missing source_diagnostics error[E0609] && source_diagnostics.rs:74:39"
  "mismatch source_diagnostics error[E0308] && source_diagnostics.rs:76:31 && 23 |     a: u8, && - arguments to this function are incorrect"
  "behind source_diagnostics error[E0507] && source_diagnostics.rs:80:29"
  "primitive source_diagnostics error[E0610] && source_diagnostics.rs:83:31"
  "lifetime source_diagnostics lifetime may not live long enough && source_diagnostics.rs:105:26 && !98 |"
  "element source_diagnostics error[E0508] && source_diagnostics.rs:111:25 && consider borrowing here"
  "deprecated_last source_diagnostics use of deprecated static \`OLD\` && source_diagnostics.rs:125:29"
  "deprecated_name source_diagnostics use of deprecated static \`OLD\` && source_diagnostics.rs:45:25"
  "destructor source_diagnostics error[E0509] && source_diagnostics.rs:145:25"
  "private_field target_diagnostics error[E0451] && target_diagnostics.rs:15:9"
  "non_exhaustive target_diagnostics error[E0639] && target_diagnostics.rs:29:13"
  "another_crate target_diagnostics error[E0599] && target_diagnostics.rs:36:17"
  "another_crate_without_tokens target_diagnostics error[E0599] && target_diagnostics.rs:43:17"
  "unused_in_default source_diagnostics unused variable: \`x\` && source_diagnostics.rs:54:35"
  "invalid invalid_attributes unknown_on_a_field && unknown_on_a_struct && unknown_on_another_field && unknown_on_an_alias && takes no arguments on \`impl\` blocks && unknown_next_to_as && Unknown value && unknown_that_decides && unknown_in_a_constant && not supported inside an \`impl\` block && !error[E && !cannot find && !unused"
  "beside invalid_attributes unknown_beside && error[E0308]"
  "no_source for_entries error[E0609]: no field \`old_c\` on type \`Raw\` && for_entries.rs:41:47"
  "overlap for_entries error[E0062]: field \`new_a\` && field \`new_c\` && for_entries.rs:43:53"
  "no_fit for_entries the struct has no field that fits \`old_X\` && for_entries.rs:45:50 && !error[E"
  "no_declared for_entries \`new_a\` declares no default && \`new_c\` declares no default && for_entries.rs:47:43 && !error[E"
)
status=0
for ed in 2021 2024; do
  for case in "${cases[@]}"; do
    if out=$(cargo run --offline -q -p "refield-editions-e$ed" --bin "${case}_e$ed" 2>&1); then
      echo "pass  e$ed $case: $out"
    else
      echo "FAIL  e$ed $case"
      echo "$out" | head -30
      status=1
    fi
  done
  for neg in "${negatives[@]}"; do
    read -r cfg case expected <<<"$neg"
    out=$(cargo rustc --offline -q -p "refield-editions-e$ed" --bin "${case}_e$ed" -- --cfg "$cfg" 2>&1)
    code=$?
    found=$([ $code -ne 0 ] && echo yes)
    while IFS= read -r part; do
      case $part in
        !*) ! grep -qF -- "${part#!}" <<<"$out" || found= ;;
        *) grep -qF -- "$part" <<<"$out" || found= ;;
      esac
    done <<<"${expected// && /$'\n'}"
    if [ -n "$found" ]; then
      echo "pass  e$ed $case --cfg $cfg: rejected with \"$expected\""
    else
      echo "FAIL  e$ed $case --cfg $cfg: expected a compile error with \"$expected\""
      echo "$out" | head -30
      status=1
    fi
  done
done
exit $status
