#!/usr/bin/env bash
# Runs the integration tests of `refield` as a crate of Rust 2024. `cargo test` runs them as one of
# Rust 2021.
#
# Then compiles and runs every case twice, as a crate of Rust 2021 and as one of Rust 2024. The
# comment at the top of a case says what it checks. `cargo test` does not check where the compiler
# reports errors and lints.
set -u
cd "$(dirname "$0")"
# Each line is `cfg case expected`: with `--cfg cfg`, the case must not compile. The output of the
# compiler must contain every part of `expected`, which are separated by ` && `, such as a message
# or the position of an error as `file:line:column`. A part `!text` must not be in the output.
negatives=(
  "attributed lints help: if this is intentional, prefix it with an underscore && unnecessary parentheses && unused return value of \`must_use\` && lints.rs:70:86 && !originates in the macro"
  "field_allow lints unused variable: \`unused\`"
  "field_expect lints this lint expectation is unfulfilled"
  "source_field lints use of deprecated field \`OldSourceField::a\`"
  "all_written lints use of deprecated function \`old_raw\`"
  "deprecated_target lints use of deprecated function \`old_raw\`"
  "fields post_value a value source cannot follow written fields"
  "dereference post_value a value source cannot follow written fields"
  "misplaced post_value \`source..\` must be the first entry in the body"
  "unknown field_diagnostics error[E0560] && field_diagnostics.rs:23:38"
  "duplicate field_diagnostics error[E0062] && field_diagnostics.rs:25:44"
  "wrong_type field_diagnostics error[E0308] && field_diagnostics.rs:27:41"
  "malformed field_diagnostics error[E0805] && field_diagnostics.rs:34:11"
  "no_default field_diagnostics \`a\` declares no default for \`_\` to take && field_diagnostics.rs:39:41 && !error[E"
  "no_value field_diagnostics unexpected end of input && field_diagnostics.rs:42:41"
  "wrong_result field_diagnostics error[E0308] && field_diagnostics.rs:45:17"
  "wrong_result_direct field_diagnostics error[E0308] && field_diagnostics.rs:48:27"
  "missing_direct field_diagnostics error[E0063] && field_diagnostics.rs:50:23"
  "missing_as field_diagnostics error[E0063] && field_diagnostics.rs:53:31"
  "missing_in_impl field_diagnostics error[E0063] && field_diagnostics.rs:77:26"
  "missing_omitted field_diagnostics error[E0063] && field_diagnostics.rs:75:26 && ^^^^^^^^^^^^^^^^^^^^^^^^ missing"
  "missing source_diagnostics error[E0609] && source_diagnostics.rs:74:39"
  "mismatch source_diagnostics error[E0308] && source_diagnostics.rs:76:31 && 23 |     a: u8, && - arguments to this function are incorrect"
  "behind source_diagnostics error[E0507] && source_diagnostics.rs:80:29"
  "primitive source_diagnostics error[E0610] && source_diagnostics.rs:83:31"
  "lifetime source_diagnostics lifetime may not live long enough && source_diagnostics.rs:105:26 && !98 |"
  "element source_diagnostics error[E0508] && source_diagnostics.rs:111:25 && consider borrowing here"
  "deprecated_last source_diagnostics use of deprecated static \`OLD\` && source_diagnostics.rs:125:29"
  "deprecated_name source_diagnostics use of deprecated static \`OLD\` && source_diagnostics.rs:45:25"
  "destructor source_diagnostics error[E0509] && source_diagnostics.rs:145:25"
  "another_crate source_diagnostics error[E0308] && source_diagnostics.rs:152:5 && expected \`u8\`, found \`String\`"
  "private_field target_diagnostics error[E0451] && target_diagnostics.rs:17:9"
  "private_default target_diagnostics error[E0451] && target_diagnostics.rs:17:9 && !error[E0624]"
  "non_exhaustive target_diagnostics error[E0639] && target_diagnostics.rs:40:13"
  "another_struct target_diagnostics error[E0308] && target_diagnostics.rs:44:22 && expected \`Generic<_>\`, found \`Target\` && !__refield"
  "other_arguments target_diagnostics error[E0308] && target_diagnostics.rs:46:22 && expected \`Generic<u16>\`, found \`Generic<u8>\` && !__refield"
  "no_bound target_diagnostics error[E0277] && target_diagnostics.rs:49:13"
  "no_struct target_diagnostics the struct that \`Disabled\` stands for && target_diagnostics.rs:81:32 && the struct that \`Item\` stands for && target_diagnostics.rs:83:46 && !error[E"
  "other_value target_diagnostics error[E0308] && target_diagnostics.rs:108:61"
  "another_trait target_diagnostics error[E0308] && target_diagnostics.rs:112:37 && expected \`Generic<_>\`, found \`Target\` && !__refield"
  "no_constructor target_diagnostics error[E0599] && target_diagnostics.rs:121:14 && !__refield"
  "another_crate target_diagnostics error[E0308] && target_diagnostics.rs:56:26 && expected \`SchemaOfWithArgument\`, found \`WithArgument\` && !__refield"
  "another_crate_without_tokens target_diagnostics error[E0308] && target_diagnostics.rs:63:26 && expected \`SchemaOfWithoutArgument\`, found \`WithoutArgument\` && !__refield"
  "wrong_alias target_diagnostics error[E0308] && target_diagnostics.rs:130:22 && expected \`SchemaOfGeneric\`, found \`Target\` && | struct Generic<T> { && - expected due to this && !__refield"
  "unused_in_default source_diagnostics unused variable: \`x\` && source_diagnostics.rs:54:35"
  "invalid invalid_attributes unknown_on_a_field && unknown_on_a_struct && unknown_on_another_field && unknown_on_an_alias && takes no arguments on \`impl\` blocks && unknown_next_to_as && Unknown value && unknown_that_decides && unknown_in_a_constant && !error[E && !cannot find && !unused"
  "beside invalid_attributes unknown_beside && error[E0308]"
  "unsupported invalid_attributes do not support enums and unions && invalid_attributes.rs:104:1 && can only be applied to structs, type aliases, or \`impl\` blocks && invalid_attributes.rs:110:1 && !cannot find"
  "misplaced misplaced_attributes belong to a struct or a type alias && found attribute macro \`refield\` && misplaced_attributes.rs:24:11 && misplaced_attributes.rs:30:1 && misplaced_attributes.rs:31:28 && misplaced_attributes.rs:32:27 && misplaced_attributes.rs:35:43 && misplaced_attributes.rs:38:27 && misplaced_attributes.rs:39:42 && misplaced_attributes.rs:61:27 && !error[E && !cannot find && !\`derive\`"
  "no_source for_entries error[E0609]: no field \`old_c\` on type \`Raw\` && for_entries.rs:41:47"
  "overlap for_entries error[E0062]: field \`new_a\` && field \`new_c\` && for_entries.rs:43:53"
  "no_fit for_entries the struct has no field that fits \`old_X\` && for_entries.rs:45:50 && !error[E"
  "no_declared for_entries \`new_a\` declares no default && \`new_c\` declares no default && for_entries.rs:47:43 && !error[E"
)
status=0
cargo test --offline -q -p refield-editions-e2024 --test integration || status=1
for ed in 2021 2024; do
  for case in cases/*.rs; do
    case=$(basename "$case" .rs)
    if out=$(cargo run --offline -q -p "refield-editions-e$ed" --bin "$case" 2>&1); then
      echo "pass  e$ed $case: $out"
    else
      echo "FAIL  e$ed $case"
      echo "$out" | head -30
      status=1
    fi
  done
  for neg in "${negatives[@]}"; do
    read -r cfg case expected <<<"$neg"
    out=$(cargo rustc --offline -q -p "refield-editions-e$ed" --bin "$case" -- --cfg "$cfg" 2>&1)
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
