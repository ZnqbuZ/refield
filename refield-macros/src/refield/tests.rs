use super::*;
use common::ToStringExt;
use entry::Entry;
use proc_macro2::{Delimiter, Group, TokenTree};
use quote::{ToTokens, quote};
use syn::visit_mut::VisitMut;

/// The output of an entry point, or the errors that it reports in there.
fn reported(output: Result<TokenStream>) -> Result<TokenStream> {
    struct Reports(Errors);

    impl VisitMut for Reports {
        fn visit_macro_mut(&mut self, mac: &mut syn::Macro) {
            if mac.path.segments.last().unwrap().ident == "compile_error" {
                let message = mac.parse_body::<syn::LitStr>().unwrap().value();
                self.0.push(Error::new_spanned(mac, message));
            }
        }
    }

    let output = output?;
    let mut reports = Reports(Errors::default());
    reports.visit_file_mut(&mut parse2(output.clone())?);
    reports.0.finish_with(output)
}

fn proc(args: TokenStream, input: &TokenStream) -> Result<TokenStream> {
    reported(Ok(super::proc(args, input.clone())))
}

fn derive(input: TokenStream) -> Result<TokenStream> {
    reported(super::derive(input))
}

fn prepare(input: &TokenStream) -> Result<TokenStream> {
    reported(super::prepare(input.clone()))
}

fn error_message<T, E: std::fmt::Display>(result: std::result::Result<T, E>) -> String {
    match result {
        Ok(_) => panic!("expected an error"),
        Err(error) => error.to_string(),
    }
}

/// Expand a derive and parse the generated items back with `syn`, so the
/// tests can inspect the inherent impl block and the companion macro.
fn derive_file(input: TokenStream) -> syn::File {
    parse2(derive(input).expect("derive should expand"))
        .expect("generated output should parse as items")
}

fn derived_impl(file: &syn::File) -> &syn::ItemImpl {
    file.items
        .iter()
        .find_map(|item| match item {
            Item::Impl(item_impl) => Some(item_impl),
            _ => None,
        })
        .expect("the derive emits one inherent impl block")
}

fn impl_methods(item_impl: &syn::ItemImpl) -> Vec<&syn::ImplItemFn> {
    item_impl
        .items
        .iter()
        .filter_map(|item| match item {
            syn::ImplItem::Fn(func) => Some(func),
            _ => None,
        })
        .collect()
}

/// Whether a generated method matches `name`.
///
/// Helper methods are prefixed with the schema identity (`#check_ident`),
/// which is unique per derive. A lookup written as `__refield_default_a`
/// therefore matches `__refield_check_Sample_<hash>_<seq>_default_a` by
/// suffix, while any other name must match exactly.
fn helper_name_matches(actual: &str, name: &str) -> bool {
    if name.starts_with("__refield_") {
        actual.ends_with(&name["__refield".len()..])
    } else {
        actual == name
    }
}

fn helper_method<'i>(item_impl: &'i syn::ItemImpl, name: &str) -> &'i syn::ImplItemFn {
    impl_methods(item_impl)
        .into_iter()
        .find(|func| helper_name_matches(&func.sig.ident.to_string(), name))
        .unwrap_or_else(|| panic!("expected a generated method named `{name}`"))
}

fn check_method(item_impl: &syn::ItemImpl) -> &syn::ImplItemFn {
    impl_methods(item_impl)
        .into_iter()
        .find(|func| func.sig.ident.to_string().starts_with("__refield_check_"))
        .expect("every schema generates an identity check method")
}

/// The companion macro, named `__refield__<Struct>__IN__<file>__AT__<position>__<hash>_<seq>`.
fn companion_macro<'f>(file: &'f syn::File, struct_name: &str) -> &'f syn::ItemMacro {
    let prefix = format!("__refield__{struct_name}__IN__");
    file.items
        .iter()
        .find_map(|item| match item {
            Item::Macro(item_macro)
                if item_macro
                    .ident
                    .as_ref()
                    .is_some_and(|ident| ident.to_string().starts_with(&prefix)) =>
            {
                Some(item_macro)
            }
            _ => None,
        })
        .expect("every derive emits a companion macro")
}

/// The schema in the companion macro of `Sample`, parsed like in a construction.
fn schema(file: &syn::File) -> Schema {
    fn bracketed(tokens: TokenStream) -> Option<TokenStream> {
        tokens.into_iter().find_map(|tree| match tree {
            TokenTree::Group(group) if group.delimiter() == Delimiter::Bracket => {
                Some(group.stream())
            }
            TokenTree::Group(group) => bracketed(group.stream()),
            _ => None,
        })
    }

    let arms = companion_macro(file, "Sample").mac.tokens.clone();
    let schema = bracketed(arms).expect("the companion macro has the schema in brackets");
    parse2(schema).expect("the schema parses back")
}

/// What a field of `Sample` reads and its default, with `-` for nothing. The
/// helpers are named without the common prefix, and everything without `r#`.
fn rule(file: &syn::File, field: &str) -> String {
    let schema = schema(file);
    let field = schema
        .fields
        .iter()
        .find(|candidate| candidate.target.to_string() == field)
        .unwrap_or_else(|| panic!("no field `{field}` in the schema"));
    let read = match field.r#ref {
        Some(false) => "move",
        Some(true) => "ref",
        None => "-",
    };
    let check = check_method(derived_impl(file)).sig.ident.to_string();
    let default = match &*compact(&field.default) {
        "" => "-".to_owned(),
        default => default.replace(&check, ""),
    };
    format!("{read} {default}")
}

fn companion_macro_ident(file: &syn::File, struct_name: &str) -> String {
    companion_macro(file, struct_name)
        .ident
        .as_ref()
        .expect("the companion macro has a name")
        .to_string()
}

fn assert_error<T, E: std::fmt::Display>(result: std::result::Result<T, E>, expected: &str) {
    let message = error_message(result);
    assert!(
        message.contains(expected),
        "expected `{expected}`, got `{message}`"
    );
}

/// What `__attributed!` in the output of `proc` expands to: the attributes, and the item
/// that they are put on.
fn attributed(output: TokenStream) -> Option<(String, TokenStream)> {
    let file = parse2::<syn::File>(output).ok()?;
    let [Item::Macro(definition), Item::Macro(call)] = &file.items[..] else {
        return None;
    };
    Some((compact(&definition.mac.tokens), call.mac.tokens.clone()))
}

/// Drive the same pipeline `rustc` uses: `proc`, then `derive` for structs
/// or `prepare` for carriers generated from `impl` blocks.
fn expand_refieldable(args: TokenStream, input: TokenStream) -> Result<TokenStream> {
    let expanded = proc(args, &input)?;
    match attributed(expanded.clone()) {
        Some((attrs, item)) if attrs.contains("#[derive($crate::Prepare)]") => prepare(&item),
        Some((_, item)) => derive(item),
        None => Ok(expanded),
    }
}

fn construct_input(body: TokenStream) -> TokenStream {
    quote! {
        __refield_check_test,
        [
            { value, (false), (), false },
        ],
        (Sample),
        (Sample),
        { #body }
    }
}

#[test]
fn derive_rejects_enums() {
    assert_error(
        derive(quote! { enum Sample { A } }),
        "can only be derived for structs",
    );
}

#[test]
fn proc_rejects_functions() {
    assert_error(
        proc(TokenStream::new(), &quote! { fn sample() {} }),
        "can only be applied to structs, type aliases, or `impl` blocks",
    );
}

#[test]
fn proc_rejects_as_on_structs_and_impls() {
    assert_error(
        expand_refieldable(
            quote! { as = Target },
            quote! { struct Sample { value: u8 } },
        ),
        "Unknown field: `as`. Available values: `ref`",
    );
    assert_error(
        expand_refieldable(
            quote! { as = Target },
            quote! { impl Sample { fn sample() {} } },
        ),
        "`refieldable` takes no arguments on `impl` blocks",
    );
    assert_error(
        derive(quote! {
            #[refield(as = Target)]
            struct Sample { value: u8 }
        }),
        "Unknown field: `as`. Available values: `ref`",
    );
}

#[test]
fn type_aliases_accept_as() {
    let output = expand_refieldable(
        quote! { as = Target },
        quote! {
            type Alias = <T as Trait>::Assoc;
        },
    )
    .expect("`as` is accepted on type aliases")
    .to_string();
    assert!(
        output.contains("@ __refield_alias"),
        "expected definition-site schema forwarding, got `{output}`"
    );
    assert!(output.contains("Target"), "got `{output}`");
}

#[test]
fn impls_reject_refield_attributes() {
    assert_error(
        expand_refieldable(
            TokenStream::new(),
            quote! {
                #[refield(as = Target)]
                impl Sample { fn sample() {} }
            },
        ),
        "`refield` attributes are not supported on `impl` blocks",
    );
}

#[test]
fn impls_without_nominal_paths_are_rejected() {
    assert_error(
        expand_refieldable(
            TokenStream::new(),
            quote! { impl Trait for () { fn sample() {} } },
        ),
        "require a nominal target `Self` type or associated type definitions",
    );
}

#[test]
fn an_associated_type_is_enough_for_an_impl() {
    let output = expand_refieldable(
        TokenStream::new(),
        quote! {
            impl Trait for () {
                type Config = Target;
                fn build() -> Self::Config {
                    refield!(Self::Config { ..raw })
                }
            }
        },
    )
    .expect("associated type definitions provide the schema")
    .to_string();
    assert!(
        output.contains("macro_rules ! __refield_self_requires_a_refieldable_impl"),
        "expected a local context macro, got `{output}`"
    );
    assert!(
        output.contains("Target ! { @ __refield_call"),
        "the `@assoc` arm forwards to the schema's companion macro: `{output}`"
    );
    assert!(
        output.contains("const _ : () = {"),
        "expected the impl to be wrapped in an anonymous const: `{output}`"
    );
}

#[test]
fn an_impl_resolves_every_form_of_an_associated_type() {
    let output = expand_refieldable(
        TokenStream::new(),
        quote! {
            impl Trait for Service {
                type Config = Target;
                fn build() -> Self::Config {
                    let a = refield!(<Self as Trait>::Config { ..raw });
                    let b = refield!(Self::Config { ..raw });
                    refield!(Self::Config { ..raw })
                }
            }
        },
    )
    .expect("associated types are collected")
    .to_string();
    // The method body is not rewritten: `refield!` expands later and
    // requests context through the unqualified macro.
    assert!(
        output.contains("refield ! (< Self as Trait > :: Config {"),
        "the qualified invocation must stay intact: `{output}`"
    );
    assert!(
        output.contains("refield ! (Self :: Config {"),
        "the `Self::Config` invocation must stay intact: `{output}`"
    );
    assert!(
        output.contains("@ assoc Config"),
        "expected a single `@assoc` arm for both spellings: `{output}`"
    );
    assert!(
        output.contains("Target ! { @ __refield_call"),
        "expected both arms to forward to `Target!`, got `{output}`"
    );
}

#[test]
fn an_unsupported_item_only_loses_its_refield_attributes() {
    let input = quote! {
        #[refield(unknown)]
        #[derive(Clone)]
        enum Sample {
            #[refield(ref)]
            #[default]
            A(#[refield(default)] u8),
            B,
        }
    };
    let message = "`refieldable` can only be applied to structs, type aliases, or `impl` blocks";
    let error = proc(TokenStream::new(), &input).unwrap_err();
    assert_eq!(error_messages(&error), [message]);
    let output = compact(super::proc(TokenStream::new(), input));
    let item = "#[derive(Clone)]enumSample{#[default]A(u8),B,}";
    assert!(output.starts_with(item), "`{output}`");

    // What is no item is left for `rustc` to judge.
    let input = quote! { fn sample(&self) {} };
    let output = compact(super::proc(TokenStream::new(), input));
    assert!(output.starts_with("fnsample(&self){}"), "`{output}`");
}

#[test]
fn an_invalid_argument_leaves_the_others_alone() {
    let alias = quote! { type Alias = <T as Trait>::Assoc; };
    let nominal = quote! { type Alias = Target; };
    let block = quote! { impl Target {} };
    // The arguments, the item, the messages, and what the output names anyway.
    for (args, input, expected, named) in [
        (
            quote! { as = Schema, unknown },
            &alias,
            "Unknown field: `unknown`",
            "Schema!{@__refield_alias",
        ),
        (
            quote! { unknown = 1 },
            &nominal,
            "Unknown field: `unknown`",
            "Target!{@__refield_alias",
        ),
        (
            quote! { as = Self },
            &nominal,
            "cannot resolve struct schema from `Self` alone",
            "Target!{@__refield_alias",
        ),
        (
            quote! { unknown },
            &block,
            "`refieldable` takes no arguments on `impl` blocks",
            "struct__Carrier([();{implTarget{}0}]);",
        ),
        // Only the argument could name the target, which is no other error.
        (quote! { as = 5 }, &alias, "expected identifier", "Assoc;"),
        (quote! { as = Self }, &alias, "cannot resolve", "Assoc;"),
        (quote! { as = }, &alias, "unexpected end of input", "Assoc;"),
    ] {
        let error = proc(args.clone(), input).unwrap_err();
        let messages = error_messages(&error);
        assert_eq!(messages.len(), 1, "`{args}`: {messages:?}");
        assert!(messages[0].starts_with(expected), "`{args}`: {messages:?}");
        let output = compact(super::proc(args.clone(), input.clone()));
        assert!(output.contains(named), "`{args}`: `{output}`");
    }
}

#[test]
fn proc_rejects_struct_arguments_on_type_alias_and_impl() {
    assert_error(
        expand_refieldable(quote! { ref }, quote! { type Alias = Target; }),
        "Unknown field: `ref`. Available values: `as`",
    );
    assert_error(
        expand_refieldable(quote! { ref }, quote! { impl Target { fn sample() {} } }),
        "`refieldable` takes no arguments on `impl` blocks",
    );
}

#[test]
fn messages_name_members_without_the_raw_prefix() {
    let expanded = construct(construct_input(quote! { r#value: _ }))
        .expect("the missing default is reported in the expansion")
        .to_string();
    assert!(
        expanded.contains("`value` declares no default"),
        "`{expanded}`"
    );
}

#[test]
fn call_defers_bare_self_to_the_type_checker() {
    let output = call(quote! { Self { ..raw } })
        .expect("bare `Self` is deferred to the type checker")
        .to_string();
    assert!(
        output.contains("__refield_self_requires_a_refieldable_impl"),
        "expected the context macro, got `{output}`"
    );
    assert!(
        output.contains("@ self"),
        "expected the `@self` arm, got `{output}`"
    );
}

#[test]
fn call_rejects_bare_self_as_schema() {
    assert_error(
        call(quote! { Self as Self { ..raw } }),
        "cannot resolve struct schema from `Self` alone",
    );
}

#[test]
fn call_rejects_associated_types_without_schema() {
    assert_error(
        call(quote! { <T as Trait>::Assoc { ..raw } }),
        "associated types require an explicit schema",
    );
    assert_error(
        call(quote! { Type::<T>::Assoc { ..raw } }),
        "associated types require an explicit schema",
    );
}

#[test]
fn call_accepts_associated_types_with_schema() {
    for input in [
        quote! { <T as Trait>::Assoc as Schema { ..raw } },
        quote! { <Type<T> as Trait<U>>::Assoc as Schema { ..raw } },
        quote! { Type::<T>::Assoc as Schema { ..raw } },
    ] {
        let output = call(input).expect("an explicit schema permits associated types");
        let output = output.to_string();
        assert!(
            output.contains("Schema"),
            "expected `Schema`, got `{output}`"
        );
    }
}

#[test]
fn schema_field_parses_back_into_the_shared_model() {
    let file = derive_file(quote! {
        struct Sample {
            #[refield(ref, default = 1)]
            value: u8,
            #[refield(default)]
            other: u8,
        }
    });
    let schema = schema(&file);
    let targets = schema.fields.iter().map(|field| compact(&field.target));
    // Raw identifiers are the same field in every edition.
    assert_eq!(targets.collect::<Vec<_>>(), ["r#value", "r#other"]);
    assert_eq!(rule(&file, "value"), "ref _default_value");
    assert_eq!(rule(&file, "other"), "move default");
}

// -----------------------------------------------------------------------
// Aliases skip the carrier, `impl` blocks keep it
// -----------------------------------------------------------------------

#[test]
fn type_aliases_are_expanded_without_the_carrier() {
    let output = proc(
        quote! { as = Target },
        &quote! {
            type Alias = <T as Trait>::Assoc;
        },
    )
    .expect("the alias expands directly")
    .to_string();
    assert!(
        !output.contains("__Carrier"),
        "an alias has no associated items to cfg-strip: `{output}`"
    );
    assert!(output.contains("@ __refield_alias"), "`{output}`");

    // The `impl` block still goes through the carrier.
    let carrier = proc(
        TokenStream::new(),
        &quote! { impl Target { fn sample() {} } },
    )
    .expect("the impl block is wrapped")
    .to_string();
    assert!(carrier.contains("__Carrier"), "`{carrier}`");
}

// -----------------------------------------------------------------------
// One construct block
// -----------------------------------------------------------------------

#[test]
fn construct_emits_exactly_one_marker_binding() {
    let output = construct(construct_input(quote! { ..raw }))
        .expect("a name constructs")
        .to_string();
    assert_eq!(
        output.matches("let __refield_marker =").count(),
        1,
        "one marker binding per expansion: `{output}`"
    );
    assert_eq!(
        output.matches("PhantomData").count(),
        1,
        "one `PhantomData` construction per expansion: `{output}`"
    );

    // A value source binds its temporary in the same block.
    let output = construct(construct_input(quote! { ..make_raw() }))
        .expect("a value source constructs")
        .to_string();
    assert_eq!(output.matches("let __refield_marker =").count(), 1);
    assert!(
        output.contains("let __refield_source = make_raw ()"),
        "`{output}`"
    );
}

#[test]
fn a_callback_has_nothing_that_the_user_wrote() {
    let carrier = quote! {
        struct __cb([(); { __Entries { #[allow(lint)] 0: (), 2: () }; 0 }]);
    };
    assert_eq!(
        compact(prepare(&carrier).expect("the carrier is prepared")),
        "macro_rules!__cb{($($request:tt)*)=>{$crate::prepared!{[0,2],$($request)*}};}"
    );
}

#[test]
fn an_unread_name_is_only_mentioned_in_dead_code() {
    let output = construct(construct_input(quote! { value: 1, ..raw }))
        .expect("a construction may read nothing")
        .to_string();
    assert_eq!(output.matches("raw").count(), 1, "`{output}`");
    assert!(output.contains("if false { let _ = (raw) ;"), "`{output}`");
}

#[test]
fn only_a_range_without_an_end_is_a_source() {
    let input = |body| construct(construct_input(body));
    for source in [
        quote! { raw.., },
        quote! { raw.. },
        quote! { (first..last).. },
    ] {
        input(source.clone()).unwrap_or_else(|error| panic!("`{source}`: {error}"));
    }
    for other in [quote! { raw..other }, quote! { raw..=other }] {
        assert!(input(other.clone()).is_err(), "`{other}`");
    }
}

#[test]
fn construct_rejects_tokens_after_rest() {
    assert_error(
        construct(construct_input(quote! { ..source, })),
        "cannot have a comma or fields after `..`",
    );
    assert_error(
        construct(construct_input(quote! { ..source, extra: 1 })),
        "cannot have a comma or fields after `..`",
    );
}

fn construct_pair_input(body: TokenStream) -> TokenStream {
    quote! {
        __refield_check_test,
        [
            { value, (false), (), false },
            { other, (false), (), false },
        ],
        (Sample),
        (Sample),
        { #body }
    }
}

/// The positions of `needles` in the construction expanded from `body`.
fn expanded_position(body: TokenStream, needles: &[&str]) -> Vec<usize> {
    let output = construct(construct_pair_input(body))
        .expect("the construction expands")
        .to_string();
    needles
        .iter()
        .map(|needle| {
            output
                .find(needle)
                .unwrap_or_else(|| panic!("`{needle}` is missing from `{output}`"))
        })
        .collect()
}

#[test]
fn construct_orders_the_literal_by_the_written_source_position() {
    // A source written first is read before the written fields.
    let positions = expanded_position(quote! { raw.., other: 1 }, &["(raw) . value", "other : 1"]);
    assert!(positions[0] < positions[1], "{positions:?}");

    // A name written last is read after them, like native update syntax.
    let positions = expanded_position(quote! { other: 1, ..raw }, &["(raw) . value", "other : 1"]);
    assert!(positions[0] > positions[1], "{positions:?}");

    // A value written first is bound once before the literal.
    let positions = expanded_position(
        quote! { make_raw().., other: 1 },
        &[
            "let __refield_source = make_raw () ;",
            "(__refield_source) . value",
            "other : 1",
        ],
    );
    assert!(
        positions[0] < positions[1] && positions[1] < positions[2],
        "{positions:?}"
    );
}

#[test]
fn a_placeholder_takes_the_default_that_the_field_declares() {
    let expand = |default: TokenStream, value: TokenStream| {
        construct(quote! {
            __refield_check_test,
            [ { value, (false), (#default), false } ],
            (Sample), (Sample), { value: #value, ..raw }
        })
        .expect("the construction expands")
        .to_string()
    };
    // Rust 2024 passes `_` through an `expr` fragment, in an invisible group.
    let grouped = proc_macro2::Group::new(proc_macro2::Delimiter::None, quote! { _ });
    for placeholder in [quote! { _ }, quote! { #grouped }] {
        let output = expand(quote! { default }, placeholder.clone());
        assert!(
            output.contains("value : :: core :: default :: Default :: default ()"),
            "`{output}`"
        );
        let output = expand(quote! { make }, placeholder.clone());
        assert!(
            output.contains("value : Sample :: make (__refield_marker)"),
            "`{output}`"
        );
        let output = expand(quote! {}, placeholder);
        assert!(
            output.contains("`value` declares no default for `_` to take"),
            "`{output}`"
        );
    }
    // Only a value that is nothing but `_` is a placeholder.
    let output = expand(quote! { default }, quote! { { let _ = 1; 2 } });
    assert!(output.contains("value : { let _ = 1 ; 2 }"), "`{output}`");
}

#[test]
fn construct_accepts_every_source_position() {
    for body in [
        quote! { raw.. },
        quote! { raw.., },
        quote! { raw.., other: 1 },
        quote! { raw.., other: 1, },
        quote! { make_raw()?.., other: 1 },
        quote! { &wrapper as &Raw.., other: 1 },
        quote! { Raw { value: 1, other: 2 }.., other: 1 },
        quote! { other: 1, ..raw },
        quote! { other: 1, ..raw.inner },
        quote! { other: 1, ..config::RAW },
        quote! { other: 1, ..<T as Defaults>::RAW },
        quote! { *boxed.., other: 1 },
        quote! { &raws[0].., other: 1 },
        // Without written fields, a value written last has nothing to be
        // evaluated after, so it is read exactly like `make_raw()..`.
        quote! { ..make_raw() },
        quote! { ..Raw { value: 1, other: 2 } },
    ] {
        construct(construct_pair_input(body.clone()))
            .unwrap_or_else(|err| panic!("`{body}` should construct: {err}"));
    }
}

#[test]
fn a_name_is_read_in_place_and_an_operation_runs_once() {
    let expand = |body| {
        let expanded = construct(construct_pair_input(body)).expect("the source is accepted");
        compact(expanded)
    };

    for name in [
        quote! { raw },
        quote! { self.raw },
        quote! { raw.inner.0 },
        quote! { (raw).inner },
        quote! { RAW },
        quote! { ::config::RAW.inner },
        quote! { <T as Defaults>::RAW },
    ] {
        for body in [
            quote! { ..#name },
            quote! { #name.., other: 1 },
            quote! { other: 1, ..#name },
        ] {
            let output = expand(body);
            let read = format!("({}).value", compact(&name));
            assert!(output.contains(&read), "`{output}`");
            assert!(!output.contains("__refield_source"), "`{output}`");
        }
    }

    for value in [
        quote! { make_raw() },
        quote! { *boxed },
        quote! { (*self.raw).inner },
        quote! { raws[0] },
        quote! { self.raws[self.current].inner },
        quote! { &raw },
        quote! { { RAW } },
    ] {
        for body in [quote! { ..#value }, quote! { #value.., other: 1 }] {
            let output = expand(body);
            let binding = format!("let__refield_source={};", compact(&value));
            assert!(output.contains(&binding), "`{output}`");
            assert!(output.contains("(__refield_source).value"), "`{output}`");
            assert_eq!(output.matches(&compact(&value)).count(), 1, "`{output}`");
        }
    }
}

#[test]
fn construct_rejects_a_value_source_after_written_fields() {
    for body in [
        quote! { other: 1, ..make_raw() },
        quote! { other: 1, ..Raw { value: 1, other: 2 } },
        quote! { other: 1, ..*boxed },
        quote! { other: 1, ..(*boxed).inner },
        quote! { other: 1, ..raws[0] },
        quote! { other: 1, ..&raw },
        quote! { #[cfg(any())] other: 1, ..make_raw() },
    ] {
        assert_error(
            construct(construct_pair_input(body)),
            "a value source cannot follow written fields; write it first as `source..`",
        );
    }
}

#[test]
fn construct_rejects_misplaced_or_repeated_sources() {
    assert_error(
        construct(construct_pair_input(quote! { other: 1, raw.. })),
        "`source..` must be the first entry in the body",
    );
    assert_error(
        construct(construct_pair_input(quote! { raw.., ..raw })),
        "the source is already written first as `source..`",
    );
    assert_error(
        construct(construct_pair_input(quote! { raw.., other: 1, ..raw })),
        "the source is already written first as `source..`",
    );
}

#[test]
fn an_attributed_construction_keeps_the_source_position() {
    let output = construct(construct_pair_input(quote! {
        make_raw()..,
        #[cfg(all())]
        other: 1,
    }))
    .expect("an attributed construction expands")
    .to_string();
    assert!(
        output.contains("{ make_raw () .. , # [cfg (all ())] other : 1 , } }"),
        "the callback receives the request as it was: `{output}`"
    );
    assert!(
        output.contains("__Entries { # [cfg (all ())] 0 : () }"),
        "`rustc` only sees the attributes: `{output}`"
    );

    let request = construct_pair_input(quote! { make_raw().., #[cfg(all())] other: 2 });
    let rendered = prepared(quote! { [0], #request })
        .expect("the construction is expanded")
        .to_string();
    let source = rendered.find("let __refield_source = make_raw () ;");
    let auto = rendered.find("(__refield_source) . value");
    let written = rendered.find("other : 2");
    assert!(
        source.is_some() && source < auto && auto < written,
        "the literal reads the source first: `{rendered}`"
    );
}

// -----------------------------------------------------------------------
// Definition-site helper methods
// -----------------------------------------------------------------------

// -----------------------------------------------------------------------
// Helper visibility
// -----------------------------------------------------------------------

#[test]
fn helper_visibility_matches_the_field_visibility() {
    let file = derive_file(quote! {
        pub struct Sample {
            #[refield(default = 1)]
            a: u8,
            #[refield(default = 2)]
            pub(crate) b: u8,
            #[refield(default = 3)]
            pub c: u8,
        }
    });
    let item_impl = derived_impl(&file);

    let vis_of = |name: &str| {
        helper_method(item_impl, name)
            .vis
            .to_token_stream()
            .to_string()
            .replace(' ', "")
    };
    assert_eq!(
        vis_of("__refield_default_a"),
        "",
        "private field, private fn"
    );
    assert_eq!(vis_of("__refield_default_b"), "pub(crate)");
    assert_eq!(vis_of("__refield_default_c"), "pub");

    // The schema identity method is always callable from other crates.
    let check = check_method(item_impl);
    assert!(matches!(check.vis, syn::Visibility::Public(_)));
    assert!(
        check.sig.constness.is_some(),
        "`#check_ident` is `pub const fn`"
    );
}

#[test]
fn helper_visibility_covers_restricted_forms() {
    let file = derive_file(quote! {
        pub struct Sample {
            #[refield(default = 1)]
            pub(super) a: u8,
            #[refield(default = 1)]
            pub(in crate::nested) b: u8,
        }
    });
    let item_impl = derived_impl(&file);
    let vis_of = |name: &str| {
        helper_method(item_impl, name)
            .vis
            .to_token_stream()
            .to_string()
            .replace(' ', "")
    };
    assert_eq!(vis_of("__refield_default_a"), "pub(super)");
    assert_eq!(vis_of("__refield_default_b"), "pub(incrate::nested)");
}

#[test]
fn generated_helpers_allow_private_interface_lints() {
    // A field may mention a type that is only reachable inside the
    // defining module. The helper's visibility mirrors the field, so its
    // signature mentions that type too; the generated method therefore
    // carries `#[allow(private_interfaces, private_bounds)]` so the
    // expansion stays clean under a crate-level `deny`. The integration tests
    // exercise the same shapes. A helper's body is the user's expression, so it
    // allows nothing else: the user's own lints must still fire there.
    let file = derive_file(quote! {
        pub struct Sample {
            #[refield(default = Default::default())]
            pub value: u8,
        }
    });
    let item_impl = derived_impl(&file);
    for method in impl_methods(item_impl) {
        let rendered = method.to_token_stream().to_string();
        assert!(
            rendered.contains("private_interfaces") && rendered.contains("private_bounds"),
            "every generated method must allow the private-interface lints: `{rendered}`"
        );
        let name = method.sig.ident.to_string();
        if name.contains("_default_") {
            assert!(
                !rendered.contains("clippy")
                    && !rendered.contains("unused_variables")
                    && !rendered.contains("non_snake_case")
                    && !rendered.contains("dead_code"),
                "a helper must not silence lints in the user's expression: `{rendered}`"
            );
        }
    }
}

#[test]
fn lint_levels_reach_what_is_generated_from_the_item() {
    let file = derive_file(quote! {
        #[deny(at_the_struct)]
        #[must_use]
        struct Sample {
            #[refield(default = 1)]
            #[warn(warned)]
            #[expect(expected, reason = "why")]
            #[forbid(forbidden)]
            #[doc = "documented"]
            value: u8,
            #[refield(default = 1)]
            other: u8,
        }
    });
    let item_impl = derived_impl(&file);
    let levels = |attrs: &[syn::Attribute]| {
        let levels = attrs.iter().map(|attr| attr.meta.to_token_stream());
        let levels = levels.map(|meta| meta.to_string().replace(' ', ""));
        levels.collect::<Vec<_>>()
    };
    assert_eq!(
        levels(&item_impl.attrs),
        ["automatically_derived", "deny(at_the_struct)"]
    );
    let value = levels(&helper_method(item_impl, "__refield_default_value").attrs);
    let shared = levels(&helper_method(item_impl, "__refield_default_other").attrs);
    let own = value.into_iter().filter(|level| !shared.contains(level));
    assert_eq!(
        own.collect::<Vec<_>>(),
        [
            "warn(warned)",
            r#"allow(expected,reason="why")"#,
            "deny(forbidden)",
        ]
    );
}

// -----------------------------------------------------------------------
// Unique identifiers across definitions
// -----------------------------------------------------------------------

#[test]
fn companion_and_check_identifiers_are_unique_across_derives() {
    // Two identical derives at the same span share the same hash and
    // differ in `seq` (`0` vs `1`).
    let tokens = quote! {
        struct Duplicate { value: u8 }
    };
    let first = derive_file(tokens.clone());
    let second = derive_file(tokens);

    let first_check = check_method(derived_impl(&first)).sig.ident.to_string();
    let second_check = check_method(derived_impl(&second)).sig.ident.to_string();
    assert_ne!(first_check, second_check);

    let first_macro = companion_macro_ident(&first, "Duplicate");
    let second_macro = companion_macro_ident(&second, "Duplicate");
    assert_ne!(first_macro, second_macro);

    assert!(first_check.starts_with("__refield_check__Duplicate__IN__"));
    let suffix1 = first_check
        .strip_prefix("__refield_check__Duplicate__IN__")
        .expect("the schema ident embeds the struct name")
        .rsplit_once("__")
        .expect("the schema ident ends in `__<hash>_<seq>`")
        .1;
    let (hash1, seq1) = suffix1
        .rsplit_once('_')
        .expect("the schema ident ends in `<hash>_<seq>`");
    assert_eq!(hash1.len(), 16, "hash is 64-bit hex: `{hash1}`");
    assert!(hash1.chars().all(|c| c.is_ascii_hexdigit()));

    let suffix2 = second_check
        .strip_prefix("__refield_check__Duplicate__IN__")
        .expect("the schema ident embeds the struct name")
        .rsplit_once("__")
        .expect("the schema ident ends in `__<hash>_<seq>`")
        .1;
    let (hash2, seq2) = suffix2
        .rsplit_once('_')
        .expect("the schema ident ends in `<hash>_<seq>`");
    assert_eq!(
        hash2, hash1,
        "identical derives at the same span share hash"
    );
    assert_eq!(seq1, "0");
    assert_eq!(seq2, "1");

    // Distinct structs (or structs at different line/column spans via
    // `parse_fixture`) get distinct hashes and each starts with `seq == "0"`.
    let third = derive_file(parse_fixture("struct Duplicate { value: u8 }\n"));
    let fourth = derive_file(parse_fixture("\nstruct Duplicate { value: u8 }\n"));
    let third_check = check_method(derived_impl(&third)).sig.ident.to_string();
    let fourth_check = check_method(derived_impl(&fourth)).sig.ident.to_string();
    let (hash3, seq3) = third_check
        .strip_prefix("__refield_check__Duplicate__IN__")
        .unwrap()
        .rsplit_once("__")
        .unwrap()
        .1
        .rsplit_once('_')
        .unwrap();
    let (hash4, seq4) = fourth_check
        .strip_prefix("__refield_check__Duplicate__IN__")
        .unwrap()
        .rsplit_once("__")
        .unwrap()
        .1
        .rsplit_once('_')
        .unwrap();
    assert_ne!(hash3, hash4, "distinct spans yield distinct hashes");
    assert_eq!(seq3, "0");
    assert_eq!(seq4, "0");

    assert!(first_macro.starts_with("__refield__Duplicate__IN__"));
}

/// One `macro_rules!` definition generates structs that read the same and share
/// every position except those of the tokens passed by the caller. `seq` starts
/// over in every crate, so the hash has to tell them apart by these positions.
#[test]
fn identifiers_distinguish_structs_generated_by_one_macro_rules_definition() {
    let generate = |argument: &str| {
        let ty = parse_fixture(argument);
        let file = derive_file(quote! {
            struct Generated { value: #ty }
        });
        [
            check_method(derived_impl(&file)).sig.ident.to_string(),
            companion_macro_ident(&file, "Generated"),
        ]
    };
    for (first, second) in generate("u8").iter().zip(&generate("\n    u8")) {
        // Both are the first with their hash, as they would be in two crates.
        let first = first.strip_suffix("_0").expect("a hash of its own");
        let second = second.strip_suffix("_0").expect("a hash of its own");
        assert_ne!(first, second);
    }
}

// -----------------------------------------------------------------------
// String-literal attribute parsing
// -----------------------------------------------------------------------

fn derive_field_error(attribute: TokenStream) -> String {
    error_message(derive(quote! {
        struct Sample {
            #[refield(#attribute)]
            value: u8,
        }
    }))
}

#[test]
fn default_preserves_string_literals_and_non_expr_keys_reject_strings() {
    let file = derive_file(quote! {
        struct Sample {
            #[refield(default = "hello")]
            greeting: &'static str,
        }
    });
    let item_impl = derived_impl(&file);
    let helper = helper_method(item_impl, "__refield_default_greeting");
    assert!(
        matches!(
            &helper.block.stmts[..],
            [syn::Stmt::Expr(
                syn::Expr::Lit(syn::ExprLit {
                    lit: syn::Lit::Str(lit),
                    ..
                }),
                None,
            )] if lit.value() == "hello"
        ),
        "the default expression must remain the string literal \"hello\""
    );

    // Only a default is any expression. Everywhere else, a string is no code.
    assert_error(
        proc(quote! { as = "Target" }, &quote! { type Alias = Target; }),
        "expected identifier",
    );
}

// -----------------------------------------------------------------------
// Field attribute validation
// -----------------------------------------------------------------------

#[test]
fn duplicate_keys_within_one_attribute_are_rejected() {
    for (attribute, key) in [
        (quote! { default, default = 1 }, "default"),
        (quote! { ref, ref }, "ref"),
    ] {
        let message = derive_field_error(attribute);
        assert!(
            message
                .to_lowercase()
                .contains(&format!("duplicate field `{key}`")),
            "expected a duplicate `{key}` diagnostic, got `{message}`"
        );
    }
}

#[test]
fn duplicate_keys_across_default_attributes_are_rejected() {
    // It makes no difference whether both keys are written in one attribute.
    for (first, second, key) in [
        (quote! { default }, quote! { default = 1 }, "default"),
        (quote! { ref }, quote! { ref }, "ref"),
    ] {
        let message = error_message(derive(quote! {
            struct Sample {
                #[refield(#first)]
                #[refield(#second)]
                value: u8,
            }
        }));
        assert!(
            message
                .to_lowercase()
                .contains(&format!("duplicate field `{key}`")),
            "expected a duplicate `{key}` diagnostic, got `{message}`"
        );
    }
}

#[test]
fn a_default_in_parentheses_needs_a_where_clause() {
    for value in [quote! { 1 }, quote! { const { 1 } }, quote! {}] {
        let message = derive_field_error(quote! { default(#value) });
        assert!(message.contains("expected `where`"), "`{value}`: {message}");
    }
    let message = derive_field_error(quote! { default(where u8: Copy) });
    assert!(message.contains("expected curly braces"), "{message}");
}

#[test]
fn unknown_field_attribute_is_rejected() {
    let message = derive_field_error(quote! { nonexistent });
    assert!(
        message.to_lowercase().contains("unknown field") && message.contains("nonexistent"),
        "got `{message}`"
    );
}

#[test]
fn a_default_says_what_it_needs() {
    // The field, and the helper's `where` clause without `Sized`.
    for (attribute, expected) in [
        (
            quote! { default(where T: Clone, U: Default { make() }) },
            "whereT:Clone,U:Default,",
        ),
        (quote! { default = make() }, "where"),
    ] {
        let file = derive_file(quote! {
            struct Sample<T, U> {
                #[refield(#attribute)]
                value: T,
                marker: U,
            }
        });
        let method = helper_method(derived_impl(&file), "__refield_default_value");
        let clause = compact(&method.sig.generics.where_clause);
        let sized = "(T):::core::marker::Sized,";
        assert_eq!(clause.replace(sized, ""), expected, "`{attribute}`");
    }
}

// -----------------------------------------------------------------------
// `CallInput` validation
// -----------------------------------------------------------------------

#[test]
fn call_requires_a_brace_after_the_type_path() {
    assert_error(call(quote! { Target }), "expected `{` after type path");
    assert_error(
        call(quote! { Target as Schema }),
        "expected `{` after type path",
    );
}

#[test]
fn call_rejects_trailing_tokens_after_the_body() {
    assert_error(
        call(quote! { Target { ..raw } extra }),
        "unexpected tokens after struct initialization body",
    );
    assert_error(
        call(quote! { Target as Schema { ..raw } extra }),
        "unexpected tokens after struct initialization body",
    );
}

#[test]
fn call_rejects_associated_types_in_the_schema_position() {
    let message = error_message(call(quote! { Alias as Type::<T>::Assoc { ..raw } }));
    assert!(
        message.contains("schema path after `as` cannot be an associated type"),
        "got `{message}`"
    );
}

// -----------------------------------------------------------------------
// Struct-level keys
// -----------------------------------------------------------------------

#[test]
fn a_default_is_const_if_it_is_a_const_block() {
    for (attribute, konst) in [
        (quote! { default = 1 }, false),
        (quote! { default = const { 1 } }, true),
        // Parentheses and braces do not matter, but anything else may run code.
        (quote! { default = ({ const { 1 } }) }, true),
        (
            quote! { default(where u8: Make { const { u8::NEW } }) },
            true,
        ),
        (quote! { default = const { 1 } + make() }, false),
        (quote! { default = { make(); const { 1 } } }, false),
    ] {
        let file = derive_file(quote! {
            struct Sample {
                #[refield(#attribute)]
                value: u8,
            }
        });
        let method = helper_method(derived_impl(&file), "__refield_default_value");
        assert_eq!(method.sig.constness.is_some(), konst, "`{attribute}`");
    }
}

#[test]
fn it_makes_no_difference_how_a_rule_is_split_over_attributes() {
    let expand = |attributes: &str| {
        let file = derive_file(
            format!("struct Sample<T> {{ {attributes} value: T }}")
                .parse()
                .unwrap(),
        );
        let mut method = helper_method(derived_impl(&file), "__refield_default_value").clone();
        method.sig.ident = format_ident!("helper");
        (compact(method), rule(&file, "value"))
    };
    let keys = ["ref", "default(where T: Make { make() })"];
    let split = keys.map(|key| format!("#[refield({key})]")).concat();
    assert_eq!(
        expand(&format!("#[refield({})]", keys.join(", "))),
        expand(&split)
    );
}

#[test]
fn a_field_says_whether_to_borrow() {
    let file = derive_file(quote! {
        #[refield(ref)]
        struct Sample {
            borrowed: u8,
            #[refield(ref = false)]
            owned: u8,
        }
    });
    assert_eq!(rule(&file, "borrowed"), "ref -");
    assert_eq!(rule(&file, "owned"), "move -");
}

#[test]
fn struct_level_keys_are_rejected_on_type_aliases() {
    assert_error(
        expand_refieldable(quote! { ref }, quote! { type Alias = Target; }),
        "Unknown field: `ref`. Available values: `as`",
    );
    assert_error(
        expand_refieldable(
            TokenStream::new(),
            quote! {
                #[refield(as = Target)]
                type Alias = Target;
            },
        ),
        "`refield` attributes are not supported on type aliases; pass arguments to `#[refieldable(...)]`",
    );
}

#[test]
fn struct_level_duplicate_and_unknown_keys_are_rejected() {
    for (attribute, expected) in [
        (quote! { ref, ref }, "Duplicate field `ref`"),
        (quote! { default }, "Unknown field: `default`"),
        (quote! { nonexistent }, "Unknown field: `nonexistent`"),
    ] {
        let message = error_message(derive(quote! {
            #[refield(#attribute)]
            struct Sample { value: u8 }
        }));
        assert!(
            message.contains(expected),
            "expected `{expected}`, got `{message}`"
        );
    }
}

// -----------------------------------------------------------------------
// Diagnostic count and span attribution
// -----------------------------------------------------------------------

/// Parse a fixture exactly the way `rustc` hands it to the macro.
///
/// `proc-macro2` records a span only for tokens that were parsed from a
/// string; tokens built with `quote!` carry a call-site span that has no
/// line or column. Every span test therefore starts from source text, and
/// `///` doc comments become `#[doc = "..."]` attributes exactly as the
/// compiler does it.
fn parse_fixture(source: &str) -> TokenStream {
    TokenStream::from_str(source).unwrap_or_else(|error| panic!("fixture should tokenize: {error}"))
}

/// One `(line, column)` position, zero-based as `span-locations` reports it.
type Position = (usize, usize);

/// The `(start, end)` range of a token stream's first and last token.
///
/// `syn::Error::to_compile_error` renders each diagnostic as
/// `::core::compile_error!{...}` whose punctuation and group carry the
/// error's start span and whose closing group carries its end span, so the
/// first and last tokens recover both halves of the range.
fn token_span(tokens: &TokenStream) -> (Position, Position) {
    let all: Vec<_> = tokens.clone().into_iter().collect();
    let first = all.first().expect("a compile_error stream is never empty");
    let last = all.last().expect("a compile_error stream is never empty");
    let start = first.span().start();
    let end = last.span().end();
    ((start.line, start.column), (end.line, end.column))
}

/// Number of diagnostics packed into one `syn::Error`.
fn error_count(error: &syn::Error) -> usize {
    error.clone().into_iter().count()
}

/// Flatten an error (including combined errors) into one message per
/// diagnostic.
fn error_messages(error: &syn::Error) -> Vec<String> {
    error
        .clone()
        .into_iter()
        .map(|error| error.to_string())
        .collect()
}

use std::str::FromStr;

#[test]
fn diagnostic_spans_point_at_the_offending_tokens() {
    // Every case is `(fixture, expected message, expected (start, end))`.
    // Columns are zero-based and the end is exclusive, exactly as
    // `proc-macro2`'s `span-locations` feature reports them.
    let struct_cases: &[(&str, &str, (Position, Position))] = &[
        (
            "#[refield(unknown)]\nstruct Sample { value: u8 }\n",
            "Unknown field: `unknown`. Available values: `ref`",
            ((1, 10), (1, 17)),
        ),
        // Struct-level keys that only exist per field point at the key.
        (
            "#[refield(default)]\nstruct Sample { value: u8 }\n",
            "Unknown field: `default`. Available values: `ref`",
            ((1, 10), (1, 17)),
        ),
        // A duplicate key points at the second occurrence, on line 2.
        (
            "#[refield(ref)]\n#[refield(ref)]\nstruct Sample { value: u8 }\n",
            "Duplicate field `ref`",
            ((2, 10), (2, 13)),
        ),
    ];
    for (source, expected, span) in struct_cases {
        let error = derive(parse_fixture(source)).unwrap_err();
        assert_eq!(error_count(&error), 1, "one diagnostic for `{source}`");
        assert_eq!(error.to_string(), *expected);
        assert_eq!(token_span(&error.to_compile_error()), *span, "`{source}`");
    }

    let field_cases: &[(&str, &str, (Position, Position))] = &[
        // The error points at the key inside the field attribute.
        (
            "struct Sample {\n    #[refield(nonexistent)]\n    value: u8,\n}\n",
            "Unknown field: `nonexistent`. Available values: `default`, `ref`",
            ((2, 14), (2, 25)),
        ),
        // A value that means nothing points at the value.
        (
            "struct Sample {\n    #[refield(ref = \"yes\")]\n    value: u8,\n}\n",
            "Unknown value: `yes`",
            ((2, 20), (2, 25)),
        ),
    ];
    for (source, expected, span) in field_cases {
        let error = derive(parse_fixture(source)).unwrap_err();
        assert_eq!(error_count(&error), 1, "one diagnostic for `{source}`");
        assert_eq!(error.to_string(), *expected, "`{source}`");
        assert_eq!(token_span(&error.to_compile_error()), *span, "`{source}`");
    }
}

#[test]
fn item_level_diagnostic_spans_skip_doc_comments() {
    // A leading doc comment is an attribute too. The diagnostic must still
    // point at `fn` on the following line.
    let error = proc(
        TokenStream::new(),
        &parse_fixture("/// Docs for a function.\nfn sample() {}\n"),
    )
    .unwrap_err();
    assert_eq!(error_count(&error), 1);
    assert_eq!(
        error.to_string(),
        "`refieldable` can only be applied to structs, type aliases, or `impl` blocks"
    );
    assert_eq!(token_span(&error.to_compile_error()), ((2, 0), (2, 14)));

    let error = derive(parse_fixture("/// Docs for an enum.\nenum Sample { A }\n")).unwrap_err();
    assert_eq!(error_count(&error), 1);
    assert_eq!(
        error.to_string(),
        "`Refield` can only be derived for structs"
    );
    let error = derive(quote! { union Sample { a: u8 } }).unwrap_err();
    assert_eq!(
        error.to_string(),
        "`Refield` can only be derived for structs"
    );
}

#[test]
fn type_alias_and_impl_diagnostic_spans() {
    let error = proc(
        TokenStream::new(),
        &parse_fixture("#[refield(ref)]\ntype Alias = Target;\n"),
    )
    .unwrap_err();
    assert_eq!(error_count(&error), 1);
    assert_eq!(
        error.to_string(),
        "`refield` attributes are not supported on type aliases; pass arguments to `#[refieldable(...)]`"
    );
    assert_eq!(token_span(&error.to_compile_error()), ((1, 0), (1, 15)));

    // The offending attribute inside the `impl` block is highlighted, not
    // the whole block.
    let error = expand_refieldable(
        TokenStream::new(),
        parse_fixture("impl Target {\n    #[refield(ref)]\n    fn sample() {}\n}\n"),
    )
    .unwrap_err();
    assert_eq!(error_count(&error), 1);
    assert_eq!(
        error.to_string(),
        "`refield` attributes are not supported inside an `impl` block"
    );
    assert_eq!(token_span(&error.to_compile_error()), ((2, 4), (2, 19)));
}

#[test]
fn type_alias_as_path_is_validated_at_the_definition_site() {
    for (args, expected) in [
        (
            "as = Self",
            "cannot resolve struct schema from `Self` alone; use a concrete schema path after `as`",
        ),
        (
            "as = Type::<T>::Assoc",
            "schema path after `as` cannot be an associated type",
        ),
    ] {
        let error = proc(
            parse_fixture(args),
            &parse_fixture("type Alias = <T as Trait>::Assoc;\n"),
        )
        .unwrap_err();
        assert_eq!(error_count(&error), 1);
        assert_eq!(error.to_string(), expected);
    }

    // A generic schema path keeps its arguments for the literal while the
    // forwarded macro path has them stripped.
    let output = proc(
        parse_fixture("as = Target::<u32>"),
        &parse_fixture("type Alias = Target<u32>;\n"),
    )
    .expect("`as = Target::<u32>` is a valid schema path")
    .to_string();
    assert!(
        output.contains("type Alias = Target < u32 > ;"),
        "the alias keeps its own generic arguments: `{output}`"
    );
    assert!(
        output.contains("Target ! { @ __refield_alias"),
        "the companion macro path drops the generic arguments: `{output}`"
    );
}

#[test]
fn type_alias_as_is_read_as_a_path() {
    // Every case is `(arguments, expected message, expected (start, end))`.
    for (args, expected, span) in [
        // Without its `<T as Trait>::`, this would be another path.
        (
            "as = <T as Trait>::Assoc",
            "expected identifier",
            ((1, 5), (1, 6)),
        ),
        ("as = [u8; 3]", "expected identifier", ((1, 5), (1, 6))),
    ] {
        let error = proc(
            parse_fixture(args),
            &parse_fixture("type Alias = <T as Trait>::Assoc;\n"),
        )
        .unwrap_err();
        assert_eq!(error_count(&error), 1, "{args}");
        assert_eq!(error.to_string(), expected, "{args}");
        assert_eq!(token_span(&error.to_compile_error()), span, "{args}");
    }
}

#[test]
fn the_fields_of_a_struct_with_invalid_attributes_inherit_the_errors() {
    let input = parse_fixture(
        "#[refield(unknown)]\npub struct Sample<T> {\n    #[refield(ref)]\n    value: T,\n    #[refield(wrong)]\n    #[deprecated]\n    other: u8,\n}\n",
    );
    let output = super::derive(input).expect("the errors are part of the output");
    let file = parse2(output).expect("the output is items");
    for field in ["value", "other"] {
        assert_eq!(rule(&file, field), "- _invalid");
    }
    let schema = schema(&file);
    assert!(!schema.fields[0].deprecated);
    assert!(schema.fields[1].deprecated);
    let invalid = helper_method(derived_impl(&file), "__refield_invalid");
    let invalid = compact(&invalid.sig.output);
    assert_eq!(invalid.matches("compile_error!").count(), 2, "`{invalid}`");
    assert_eq!(impl_methods(derived_impl(&file)).len(), 2);
}

#[test]
fn every_struct_and_field_error_is_reported_in_one_pass() {
    // The struct attribute fails *and* two fields fail. `derive` combines
    // the struct-level diagnostic with the accumulated field diagnostics,
    // producing exactly three errors in source order, each with its own
    // span and no duplicates.
    let source = "#[refield(unknown_struct)]\nstruct Sample {\n    #[refield(unknown_field)]\n    a: u8,\n    #[refield(ref, ref)]\n    b: u8,\n}\n";
    let error = derive(parse_fixture(source)).unwrap_err();
    assert_eq!(error_count(&error), 3);

    let messages = error_messages(&error);
    assert_eq!(
        messages,
        [
            "Unknown field: `unknown_struct`. Available values: `ref`",
            "Unknown field: `unknown_field`. Available values: `default`, `ref`",
            "Duplicate field `ref`",
        ]
    );

    let spans: Vec<_> = error
        .clone()
        .into_iter()
        .map(|error| token_span(&error.to_compile_error()))
        .collect();
    assert_eq!(
        spans,
        [((1, 10), (1, 24)), ((3, 14), (3, 27)), ((5, 19), (5, 22)),],
        "each diagnostic keeps the span of its own tokens"
    );
}

#[test]
fn multiple_field_errors_accumulate_without_duplicates() {
    // Two bad fields: two errors, in field order.
    let source = "struct Sample {\n    #[refield(ref, unknown_a)]\n    a: u8,\n    #[refield(untyped)]\n    b: u8,\n}\n";
    let error = derive(parse_fixture(source)).unwrap_err();
    assert_eq!(error_count(&error), 2);
    let messages = error_messages(&error);
    assert_eq!(
        messages,
        [
            "Unknown field: `unknown_a`. Available values: `default`, `ref`",
            "Unknown field: `untyped`. Available values: `default`, `ref`",
        ]
    );
    let spans: Vec<_> = error
        .clone()
        .into_iter()
        .map(|error| token_span(&error.to_compile_error()))
        .collect();
    assert_eq!(spans, [((2, 19), (2, 28)), ((4, 14), (4, 21))]);
}

#[test]
fn impl_attributes_report_every_offending_site() {
    // One error on the `impl` block itself and one on an associated item:
    // both are combined rather than the second being lost.
    let source = "#[refield(ref)]\nimpl Target {\n    #[refield(ref)]\n    fn sample() {}\n}\n";
    let error = expand_refieldable(TokenStream::new(), parse_fixture(source)).unwrap_err();
    assert_eq!(error_count(&error), 2);
    assert_eq!(
        error_messages(&error),
        [
            "`refield` attributes are not supported on `impl` blocks",
            "`refield` attributes are not supported inside an `impl` block",
        ]
    );
    let spans: Vec<_> = error
        .clone()
        .into_iter()
        .map(|error| token_span(&error.to_compile_error()))
        .collect();
    assert_eq!(spans, [((1, 0), (1, 15)), ((3, 4), (3, 19))]);
}

#[test]
fn an_attribute_is_rejected_wherever_an_impl_accepts_one() {
    let input = quote! {
        impl<#[refield(ref)] 'a, #[refield(ref)] T> Trait for Target<'a, T> {
            #[refield(ref)]
            const VALUE: u8 = 1;
            #[refield(ref)]
            type Assoc = Other;
            #[refield(ref)]
            fn sample<#[refield(ref)] U>(#[refield(ref)] &self, #[refield(ref)] value: U) {}
            #[refield(ref)]
            items!();
        }
    };
    let error = expand_refieldable(TokenStream::new(), input.clone()).unwrap_err();
    let message = "`refield` attributes are not supported inside an `impl` block";
    assert_eq!(error_messages(&error), [message; 9]);
    let (_, carrier) = attributed(proc(TokenStream::new(), &input).unwrap()).unwrap();
    let output = super::prepare(carrier).unwrap();
    assert!(!compact(output).contains("refield("));

    // An item in a body still derives `Refield`, so its attributes stay.
    let input = quote! {
        impl Target {
            fn sample() {
                #[derive(Refield)]
                struct Local { #[refield(default = kept())] a: u8 }
            }
        }
    };
    let output = expand_refieldable(TokenStream::new(), input).expect("nothing is misplaced");
    assert!(compact(output).contains("#[refield(default=kept())]"));
}

#[test]
fn an_impl_with_a_rejected_attribute_keeps_its_context_macro() {
    // The attribute is the only error: `refield!(Self { .. })` in the block
    // still finds its context.
    let output = proc(
        TokenStream::new(),
        &quote! {
            impl Target {
                #[refield(ref)]
                fn sample() {}
            }
        },
    )
    .unwrap();
    let (_, carrier) = attributed(output).unwrap();
    prepare(&carrier).unwrap_err();
    let output = super::prepare(carrier).unwrap().to_string();
    assert!(
        output.contains("macro_rules ! __refield_self_requires_a_refieldable_impl"),
        "`{output}`"
    );
    assert!(!output.contains("# [refield (ref)]"), "`{output}`");
}

#[test]
fn unparsable_attributes_do_not_consume_following_attributes() {
    // A syntax error inside one attribute leaves the next attribute on the
    // following line untouched: that is still read, and reported at line 2 only for
    // what it repeats.
    let error = derive(parse_fixture(
        "#[refield(ref = 1 +)]\n#[refield(ref)]\nstruct Sample { value: u8 }\n",
    ))
    .unwrap_err();
    assert_eq!(
        error_messages(&error),
        [
            "unexpected end of input, expected an expression",
            "Duplicate field `ref`",
        ]
    );
    let spans = error
        .into_iter()
        .map(|error| token_span(&error.to_compile_error()))
        .collect::<Vec<_>>();
    assert_eq!(spans, [((1, 0), (1, 0)), ((2, 10), (2, 13))]);

    let error = derive(parse_fixture(
        "struct Sample {\n    #[refield(default = 1 +)]\n    #[refield(ref)]\n    value: u8,\n}\n",
    ))
    .unwrap_err();
    assert_eq!(error_count(&error), 1);
    assert_eq!(token_span(&error.to_compile_error()), ((1, 0), (1, 0)));
}

#[test]
fn call_and_construct_diagnostic_spans() {
    let error = call(parse_fixture("Target")).unwrap_err();
    assert_eq!(error_count(&error), 1);
    assert_eq!(
        error.to_string(),
        "unexpected end of input, expected `{` after type path"
    );
    assert_eq!(token_span(&error.to_compile_error()), ((1, 0), (1, 0)));

    let error = call(parse_fixture("Target { ..raw } extra")).unwrap_err();
    assert_eq!(error_count(&error), 1);
    assert_eq!(
        error.to_string(),
        "unexpected tokens after struct initialization body"
    );
    assert_eq!(token_span(&error.to_compile_error()), ((1, 17), (1, 22)));

    let error = call(parse_fixture("<T as Trait>::Assoc { ..raw }")).unwrap_err();
    assert_eq!(error_count(&error), 1);
    assert!(
        error
            .to_string()
            .starts_with("associated types require an explicit schema"),
    );
    assert_eq!(
        token_span(&error.to_compile_error()),
        ((1, 0), (1, 19)),
        "the whole constructor path is highlighted"
    );

    let error = call(parse_fixture("Self as Self { ..raw }")).unwrap_err();
    assert_eq!(
        error.to_string(),
        "cannot resolve struct schema from `Self` alone; use a concrete schema path after `as`"
    );
    assert_eq!(token_span(&error.to_compile_error()), ((1, 8), (1, 12)));

    let error = call(parse_fixture("Alias as Type::<T>::Assoc { ..raw }")).unwrap_err();
    assert_eq!(
        error.to_string(),
        "schema path after `as` cannot be an associated type"
    );
    assert_eq!(token_span(&error.to_compile_error()), ((1, 9), (1, 18)));
}

#[test]
fn construct_diagnostic_spans() {
    let source_trailing = "__refield_check_test,\n[],\n(Sample),\n(Sample),\n{ ..source, }\n";
    let error = construct(parse_fixture(source_trailing)).unwrap_err();
    assert_eq!(error_count(&error), 1);
    assert_eq!(
        error.to_string(),
        "cannot have a comma or fields after `..`"
    );
    assert_eq!(token_span(&error.to_compile_error()), ((5, 10), (5, 11)));
}

#[test]
fn the_entries_that_are_left_keep_their_attributes() {
    let request = construct_input(quote! {
        #[cfg(any())] value: 1,
        #[cfg_attr(all(), allow(lint))] other: 2,
    });
    let output = compact(prepared(quote! { [1], #request }).expect("the construction is expanded"));
    assert!(
        output.contains("Sample{#[cfg_attr(all(),allow(lint))]other:2,}"),
        "`{output}`"
    );
    assert!(
        output.contains("Sample::__refield_check_test"),
        "the requested type is carried through: `{output}`"
    );
}

#[test]
fn proc_forwards_every_struct_level_argument() {
    let carrier = proc(
        parse_fixture("ref,\nunknown"),
        &parse_fixture("struct Sample { value: u8 }\n"),
    )
    .expect("`proc` forwards the arguments")
    .to_string();
    assert!(
        carrier.contains("# [refield (ref , unknown)]"),
        "`{carrier}`"
    );
}

// -----------------------------------------------------------------------
// Bodies of the helper methods
// -----------------------------------------------------------------------

#[test]
fn a_fragment_gets_parentheses_where_it_needs_them() {
    let fragment = |tokens| Group::new(Delimiter::None, tokens);
    let sum = fragment(quote! { 1 + 1 });
    let literal = fragment(quote! { S { a: 1 } });
    for (expr, expected) in [
        (quote! { #sum * 2 }, "(1+1)*2"),
        (quote! { 2 - #sum }, "2-(1+1)"),
        (quote! { #sum.pow(2) }, "(1+1).pow(2)"),
        (
            quote! { if #literal == x { 1 } else { 2 } },
            "if(S{a:1})==x{1}else{2}",
        ),
        (quote! { [#sum, 2 + #literal.a] }, "[1+1,2+S{a:1}.a]"),
        (quote! { #sum }, "1+1"),
    ] {
        assert_eq!(compact(common::ungroup(parse2(expr).unwrap())), expected);
    }
}

#[test]
fn block_expressions_are_not_wrapped_in_extra_braces() {
    let file = derive_file(quote! {
        struct Sample {
            #[refield(default = { 1 + 1 })]
            block_val: u8,
            #[refield(default = 1 + 1)]
            plain_val: u8,
        }
    });
    let item_impl = derived_impl(&file);
    for name in ["__refield_default_block_val", "__refield_default_plain_val"] {
        let helper = helper_method(item_impl, name);
        let block = match &helper.block.stmts[..] {
            [syn::Stmt::Expr(syn::Expr::Block(_), None)] => {
                panic!("the body must be one block, not a block containing a block: `{name}`")
            }
            _ => helper.block.to_token_stream().to_string(),
        };
        assert!(
            !block.contains("{ {"),
            "the expression block must be spliced in directly: `{block}`"
        );
    }
}

fn compact(tokens: impl ToTokens) -> String {
    tokens.to_token_stream().to_string().replace(' ', "")
}

// -----------------------------------------------------------------------
// One context macro, uniquely named helpers
// -----------------------------------------------------------------------

#[test]
fn only_an_impl_defines_a_context_macro() {
    let file = derive_file(quote! { struct Sample { value: u8 } });
    assert!(
        !file.items.iter().any(|item| matches!(
            item,
            Item::Macro(item_macro)
                if item_macro
                    .ident
                    .as_ref()
                    .is_some_and(|ident| ident == "__refield_self_requires_a_refieldable_impl")
        )),
        "only `#[refieldable] impl` may define `__refield_self_requires_a_refieldable_impl`"
    );
}

#[test]
fn generated_helpers_use_the_schema_identity_as_prefix() {
    let file = derive_file(quote! {
        struct Sample {
            #[refield(default = 1)]
            a: u8,
        }
    });
    let item_impl = derived_impl(&file);
    let check = check_method(item_impl).sig.ident.to_string();
    for method in impl_methods(item_impl) {
        let name = method.sig.ident.to_string();
        if name == check {
            continue;
        }
        assert!(
            name.starts_with(&format!("{check}_")),
            "`{name}` must be namespaced by `{check}`"
        );
    }
}

#[test]
fn helpers_leave_unprefixed_names_to_the_user() {
    let file = derive_file(quote! {
        struct Sample {
            #[refield(default = 1)]
            a: u8,
        }
    });
    let generated = derived_impl(&file);
    // The schema identity comes first in every name, so the user can define
    // methods that are called like the rest of it.
    let names: Vec<String> = impl_methods(generated)
        .iter()
        .map(|method| method.sig.ident.to_string())
        .collect();
    assert!(
        !names.iter().any(|name| name == "__refield_default_a"),
        "the generated helper must not use the user-facing name: `{names:?}`"
    );
    helper_method(generated, "__refield_default_a");
}

// -----------------------------------------------------------------------
// `Sized` lives on the methods that need it
// -----------------------------------------------------------------------

#[test]
fn identity_check_is_sized_but_the_struct_need_not_be() {
    let file = derive_file(quote! {
        struct Sample<T: ?Sized> {
            head: u8,
            #[refield(default = make())]
            tail: T,
        }
    });
    let item_impl = derived_impl(&file);
    let check = check_method(item_impl);
    let where_clause = check
        .sig
        .generics
        .where_clause
        .as_ref()
        .expect("the identity check requires `Self: Sized`");
    assert!(
        where_clause
            .to_token_stream()
            .to_string()
            .replace(' ', "")
            .contains("Self:::core::marker::Sized"),
        "got `{where_clause}`",
        where_clause = where_clause.to_token_stream()
    );

    let helper = helper_method(item_impl, "__refield_default_tail");
    let where_clause = helper
        .sig
        .generics
        .where_clause
        .as_ref()
        .expect("the returned value needs `T: Sized`");
    assert_eq!(compact(where_clause), "where(T):::core::marker::Sized,");
}

// -----------------------------------------------------------------------
// The macros name each other through `$crate`
// -----------------------------------------------------------------------

#[test]
fn the_output_names_no_path_to_the_crate() {
    let output = compact(proc(quote! { ref }, &quote! { struct Sample { a: u8 } }).unwrap());
    let expected = "macro_rules!__attributed{($($item:tt)*)=>{#[derive($crate::Refield)]$($item)*};}__attributed!{#[refield(ref)]structSample{a:u8}}";
    assert_eq!(output, expected);

    let output = compact(derive(quote! { struct Sample { a: u8 } }).unwrap());
    for name in ["$crate::construct!", "$crate::companion!"] {
        assert!(output.contains(name), "`{output}`");
    }
    assert!(!output.contains("refield::"), "`{output}`");
}

#[test]
fn non_nominal_self_reports_a_missing_context_rather_than_resolving() {
    let output = expand_refieldable(
        TokenStream::new(),
        quote! {
            impl Trait for () {
                type Config = Target;
                fn build() -> Self::Config {
                    refield!(Self::Config { ..raw })
                }
            }
        },
    )
    .expect("associated type definitions are enough")
    .to_string();
    assert!(
        output.contains("cannot resolve struct schema from `Self` when the `impl` target type"),
        "the `@self` arm must degrade to a clear diagnostic: `{output}`"
    );
}

// -----------------------------------------------------------------------
// Entries with `for<X>`
// -----------------------------------------------------------------------

/// The fields that `entry` writes in a struct with the fields `names`.
fn written(entry: &str, names: &[&str]) -> Vec<String> {
    let names = names
        .iter()
        .map(|name| syn::parse_str::<syn::Member>(name).unwrap());
    let schema = parse2(quote! { #({ #names, (false), (), false }),* }).unwrap();
    let entry = syn::parse_str::<Entry>(entry).expect("an entry");
    let fields = entry.fields(&schema, |name| name == "own");
    let fields = fields.unwrap_or_else(|error| panic!("{error}"));
    fields.iter().map(compact).collect()
}

#[test]
fn an_entry_with_for_writes_the_fields_that_fit() {
    for (entry, names, expected) in [
        (
            "for<X> new_X: 1",
            &["new_a", "new_max_size", "new_", "new", "renew_a", "old_a"][..],
            &["new_a:1", "new_max_size:1"][..],
        ),
        ("for<X> X_v2: 1", &["a_v2", "a_v2_b", "v2"], &["a_v2:1"]),
        // The parts around `X` do not overlap.
        ("for<X> a_X_a: 1", &["a_a", "a_b_a"], &["a_b_a:1"]),
        // An entry of its own takes precedence.
        ("for<X> X: 1", &["a", "own", "_b"], &["a:1", "_b:1"]),
        ("for<FIELD_NAME> a_FIELD_NAME: 1", &["a_b"], &["a_b:1"]),
        ("for<X> X", &["a", "b"], &["a", "b"]),
        // What stands for `X` is taken as it is written.
        (
            "for<X> a_X: f!(X, b_X)",
            &["a_01", "a_1", "a_0x10"],
            &[
                "a_01:f!(01,b_01)",
                "a_1:f!(1,b_1)",
                "a_0x10:f!(0x10,b_0x10)",
            ],
        ),
        ("#[allow(lint)] for<X> X: 1", &["a"], &["#[allow(lint)]a:1"]),
        // Without `for`, an entry writes what it says.
        ("X: raw.X", &["a"], &["X:raw.X"]),
    ] {
        assert_eq!(written(entry, names), expected, "{entry}");
    }
}

#[test]
fn whole_words_of_identifiers_are_filled_in() {
    for (value, name, expected) in [
        ("raw.old_X", "a", "raw.old_a"),
        ("raw.X_X.X_v2", "a_b", "raw.a_b_a_b.a_b_v2"),
        ("raw.r#X", "a", "raw.a"),
        // Neither a part of a word nor a literal.
        ("Xyz::MAX(xX, \"X\")", "a", "Xyz::MAX(xX,\"X\")"),
        // Every group and macro call.
        (
            "{ let t_X = [f!(X, raw.X)]; t_X }",
            "a",
            "{lett_a=[f!(a,raw.a)];t_a}",
        ),
        ("raw.t.0.X", "a", "raw.t.0.a"),
        ("raw.X.0", "0", "raw.0.0"),
        // Keywords in any edition.
        ("raw.X + old_X", "r#type", "raw.r#type+old_type"),
        ("raw.X", "gen", "raw.r#gen"),
        ("_", "a", "_"),
    ] {
        let member = syn::parse_str::<syn::Member>(name).unwrap();
        let member = match compact(&member).as_str() {
            "gen" => "r#gen".to_owned(),
            member => member.to_owned(),
        };
        assert_eq!(
            written(&format!("for<X> X: {value}"), &[name]),
            [format!("{member}:{expected}")],
            "{value}"
        );
    }
}

#[test]
fn an_entry_with_for_reports_what_is_wrong_where_it_is() {
    let word = "the name of the field must contain `X` once, as a whole word between `_`";
    for (body, expected, span) in [
        ("for<X> other: raw.X", word, ((1, 7), (1, 12))),
        ("for<X> X_X: 1", word, ((1, 7), (1, 10))),
        ("for<X> MAX: 1", word, ((1, 7), (1, 10))),
        (
            "for<X> new_X: 1",
            "the struct has no field that fits `new_X`",
            ((1, 7), (1, 12)),
        ),
        (
            "for<X> #[allow(lint)] X: 1",
            "attributes must be written in front of `for`",
            ((1, 7), (1, 21)),
        ),
        ("for<X, Y> X: 1", "expected `>`", ((1, 5), (1, 6))),
    ] {
        let output = construct(construct_input(parse_fixture(body)))
            .unwrap_or_else(|error| error.to_compile_error());
        // Errors that depend on the schema are in a block.
        let output = match output.clone().into_iter().next() {
            Some(TokenTree::Group(block)) => block.stream(),
            _ => output,
        };
        let errors = compact(&output);
        assert_eq!(errors.matches("compile_error!").count(), 1, "`{errors}`");
        assert!(output.to_string().contains(expected), "`{output}`");
        assert_eq!(token_span(&output), span, "{body}");
    }

    // `0x` is only the beginning of a number.
    let schema = parse2(quote! { { a_0x, (false), (), false } }).unwrap();
    let entry = syn::parse_str::<Entry>("for<X> a_X: X").unwrap();
    assert_eq!(
        error_message(entry.fields(&schema, |_| false).map(|_| ())),
        "`0x` is neither a name nor a number"
    );

    // All of them are reported, and only what `rustc` leaves counts.
    let output = construct(construct_input(quote! { for<X> a_X: 1, for<X> b_X: 1 })).unwrap();
    assert_eq!(compact(output).matches("compile_error!").count(), 2);
    let body = quote! { #[cfg(any())] for<X> a_X: 1 };
    let output = construct(construct_input(body)).unwrap();
    assert!(!compact(output).contains("compile_error!"));
}
