use super::*;
use common::ToStringExt;
use entry::Entry;
use proc_macro2::{Delimiter, TokenTree};
use quote::{ToTokens, quote};
use schema::Schema;
use std::str::FromStr;
use syn::visit_mut::VisitMut;

/// Returns the output of an entry point, or the errors in it as an `Err`. An entry point can
/// report an error as a `compile_error!` between the code that it generates.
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

fn error_message<T, E: std::fmt::Display>(result: std::result::Result<T, E>) -> String {
    match result {
        Ok(_) => panic!("expected an error"),
        Err(error) => error.to_string(),
    }
}

/// Returns the output of the derive as a file, so that a test can look at the `impl` block and
/// at the companion macro.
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

/// Returns the name of a generated method without the unique identifier of the struct at its end,
/// such as `__refield_default_a` for
/// `__refield_default_a__Sample__IN__<file>__AT__<position>__<hash>_<seq>`.
fn short(name: &str) -> &str {
    name.split("__Sample__IN__").next().unwrap()
}

fn helper_method<'i>(item_impl: &'i syn::ItemImpl, name: &str) -> &'i syn::ImplItemFn {
    impl_methods(item_impl)
        .into_iter()
        .find(|func| short(&func.sig.ident.to_string()) == name)
        .unwrap_or_else(|| panic!("expected a generated method named `{name}`"))
}

/// Returns the method that identifies the struct.
fn check_method(item_impl: &syn::ItemImpl) -> &syn::ImplItemFn {
    impl_methods(item_impl)
        .into_iter()
        .find(|func| {
            func.sig
                .ident
                .to_string()
                .starts_with("__refield_requires_the_struct__")
        })
        .expect("every derive generates the method `check`")
}

/// Returns the companion macro. Its name is
/// `__refield__<Struct>__IN__<file>__AT__<position>__<hash>_<seq>`.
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

/// Returns the schema in the companion macro of `Sample`.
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

/// Describes `field` of `Sample` in two words: how it reads the source (`move`, `ref`, or `-`
/// for not at all), and its default (`default`, the name of the generated method, or `-` for
/// none). The name of the method is shortened, as in `ref __refield_default_value`.
fn rule(file: &syn::File, field: &str) -> String {
    let schema = schema(file);
    let field = schema
        .fields
        .iter()
        .find(|candidate| candidate.member.to_string() == field)
        .unwrap_or_else(|| panic!("no field `{field}` in the schema"));
    let read = match field.r#ref {
        Some(false) => "move",
        Some(true) => "ref",
        None => "-",
    };
    let default = match &*compact(&field.default) {
        "" => "-".to_owned(),
        default => short(default).to_owned(),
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

/// Returns the attributes that `proc` puts on an item, and the item, or `None` if the output of
/// `proc` is something else.
fn attributed(output: TokenStream) -> Option<(String, TokenStream)> {
    let file = parse2::<syn::File>(output).ok()?;
    let [Item::Macro(definition), Item::Macro(call)] = &file.items[..] else {
        return None;
    };
    Some((compact(&definition.mac.tokens), call.mac.tokens.clone()))
}

/// Does what the compiler does for `#[refieldable(args)] input`: it calls `proc`, and then the
/// derive that `proc` has put on its output, if there is one.
fn expand_refieldable(args: TokenStream, input: TokenStream) -> Result<TokenStream> {
    let expanded = proc(args, &input)?;
    match attributed(expanded.clone()) {
        Some((_, item)) => derive(item),
        None => Ok(expanded),
    }
}

fn construct_input(body: TokenStream) -> TokenStream {
    quote! {
        Sample,
        Sample,
        check,
        [
            { value, (false), (), false },
            { other, (false), (), false },
        ],
        (Sample),
        { #body }
    }
}

#[test]
fn enums_and_unions_are_rejected() {
    for input in [
        quote! { enum Sample { A } },
        quote! { union Sample { a: u8 } },
    ] {
        for output in [
            derive(input.clone()),
            expand_refieldable(TokenStream::new(), input),
        ] {
            assert_error(output, "do not support enums and unions");
        }
    }
}

#[test]
fn proc_rejects_functions() {
    assert_error(
        proc(TokenStream::new(), &quote! { fn sample() {} }),
        "can only be applied to structs, type aliases, or `impl` blocks",
    );
}

#[test]
fn every_item_has_arguments_of_its_own() {
    for (args, item, expected) in [
        (
            quote! { as = Target },
            quote! { struct Sample { value: u8 } },
            "Unknown field: `as`. Available values: `ref`",
        ),
        (
            quote! { ref },
            quote! { type Alias = Target; },
            "Unknown field: `ref`. Available values: `as`",
        ),
        (
            quote! { as = Target },
            quote! { impl Sample { fn sample() {} } },
            "`refieldable` takes no arguments on `impl` blocks",
        ),
    ] {
        assert_error(expand_refieldable(args, item), expected);
    }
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
        "the companion macro of the target gets the alias, got `{output}`"
    );
    assert!(output.contains("Target"), "got `{output}`");
}

/// If an alias is another type, the error says which struct the schema belongs to. So the companion
/// macro of the alias, and that of an alias of the alias, has the name of the struct.
#[test]
fn the_companion_macro_of_an_alias_keeps_the_name_of_the_struct() {
    let output = compact(companion(quote! { (pub), Alias, Target, check, [] }).unwrap());
    let direct = "$crate::construct!{Alias,Target,check,[],(),{$($body)*}}";
    assert!(output.contains(direct), "`{output}`");
    let alias = "$crate::companion!{($($vis)*),$ident,Target,check,[]}";
    assert!(output.contains(alias), "`{output}`");

    let input = quote! { Alias, Target, check, [], (Alias), {} };
    let output = compact(construct(input).unwrap());
    let compared = "{structSchemaOfTarget;let_:SchemaOfTarget=(__refield_base).1;}";
    assert!(output.contains(compared), "`{output}`");
}

#[test]
fn an_impl_block_stays_as_it_is() {
    let block = quote! {
        impl<'a> Trait for Raw<'a> {
            #[cfg(all())]
            type View<'b> = Model<'b>;
            fn build(&self) -> Self::View<'_> { refield!(<Self as Trait>::View { ..self }) }
        }
    };
    let output = compact(expand_refieldable(TokenStream::new(), block.clone()).unwrap());
    // The macro in front of the block knows the types.
    let types =
        "$crate::context!{[(Self,Raw<'a>),#[cfg(all())](View<'b>,Model<'b>)],$($construction)*}";
    assert!(output.contains(types), "`{output}`");
    let end = format!("{}}};", compact(block));
    assert!(output.ends_with(&end), "`{output}`");
}

#[test]
fn a_construction_in_a_block_follows_the_definitions_to_a_struct() {
    let types = quote! {
        (Self, module::Target<u8>),
        (Output, Self),
        (Chained, (Self::Output)),
        // The types are found by their names alone. So these types of another trait lead back to
        // themselves, or to a type that the block does not define.
        (Same, <Self as Other>::Same),
        (First, <Self as Other>::Second),
        (Second, <Self as Other>::First),
        (Unknown, <Self as Other>::Elsewhere),
        (Tuple, (u8, u8)),
        (Projection, <T as Other>::Type),
        (r#type, Self),
    };
    // The names, and the one that has no definition as a struct, or none that is left.
    for (name, unknown) in [
        ("Self", None),
        ("Output", None),
        ("Chained", None),
        ("r#type", None),
        ("Same", Some("Same")),
        ("First", Some("First")),
        ("Second", Some("Second")),
        ("Unknown", Some("Elsewhere")),
        ("Tuple", Some("Tuple")),
        ("Projection", Some("Projection")),
        ("r#fn", Some("fn")),
    ] {
        let construction = parse_fixture(&format!("{name}, (Alias, Self::{name}), {{ ..raw }}"));
        let output = context(quote! { [#types], #construction });
        let Some(unknown) = unknown else {
            let call = format!("module::Target!{{@__refield_call(Alias,Self::{name}),{{..raw}}}}");
            assert_eq!(compact(output.unwrap()), call);
            continue;
        };
        let error = output.unwrap_err();
        let shown = name.trim_start_matches("r#");
        assert_eq!(
            error.to_string(),
            format!(
                "cannot find the struct that `{shown}` stands for, because this `#[refieldable] \
                impl` block does not define `{unknown}` as a struct or a type alias; specify \
                `as Schema`"
            )
        );
        // The error is at the name that the user has written.
        let span = ((1, 0), (1, name.len()));
        assert_eq!(token_span(&error.to_compile_error()), span);
    }
}

/// `<Self as Build>::Own` is not complete without its generic arguments. If they are left out, the
/// struct literal has the path of the definition, which is then the last path.
#[test]
fn a_definition_completes_a_path_without_generic_arguments() {
    let types = quote! {
        (Self, Target),
        (Plain, Model<u8>),
        (Own<T>, Model<T>),
        (Chained<T>, <Self as Build>::Own<T>),
        (Short<T>, Self::Own<T>),
    };
    for (name, paths, definition) in [
        ("Own", "<Self as Build>::Own", ", Model::<>"),
        ("Own", "Alias, <Self as Build>::Own", ", Model::<>"),
        ("Own", "<Self as Build>::Own::<u8>", ""),
        ("Own", "Self::Own", ""),
        ("Plain", "<Self as Build>::Plain", ""),
        ("Chained", "<Self as Build>::Chained", ", Model::<>"),
        ("Short", "<Self as Build>::Short", ", Self::Own::<>"),
    ] {
        let construction = parse_fixture(&format!("{name}, ({paths}), {{ ..raw }}"));
        let output = compact(context(quote! { [#types], #construction }).unwrap());
        let call = format!("Model!{{@__refield_call({paths}{definition}),{{..raw}}}}");
        assert_eq!(output, call.replace(' ', ""));
    }
}

#[test]
fn the_compiler_applies_the_attributes_of_the_types_of_a_block() {
    let construction = quote! { Output, (Self::Output), { ..raw } };
    let output = compact(
        context(quote! { [(Self, Target), #[cfg(a)] (Output, Self)], #construction }).unwrap(),
    );
    assert!(
        output.contains("((Self,Target),#[cfg(a)](Output,Self));"),
        "the carrier has the types with their attributes: `{output}`"
    );
    let input = format!("!{{context{}}}}}", compact(construction));
    assert!(
        output.ends_with(&input),
        "the callback receives the construction: `{output}`"
    );
}

#[test]
fn an_unsupported_item_stays_as_it_is() {
    // The second one is not an item. The compiler reports that itself.
    for input in [
        quote! { trait Sample { #[inline] fn sample(); } },
        quote! { fn sample(&self) {} },
    ] {
        let output = compact(super::proc(TokenStream::new(), input.clone()));
        assert!(output.starts_with(&compact(input)), "`{output}`");
    }
}

#[test]
fn an_invalid_argument_leaves_the_others_alone() {
    let alias = quote! { type Alias = <T as Trait>::Assoc; };
    let nominal = quote! { type Alias = Target; };
    let block = quote! { impl Target {} };
    // The arguments, the item, the expected messages, and what the output contains although
    // there is an error.
    for (args, input, expected, named) in [
        (
            quote! { as = Schema, unknown },
            &alias,
            "Unknown field: `unknown`",
            "Schema!{@__refield_alias",
        ),
        (
            quote! { as = Schema, as = Other },
            &alias,
            "Duplicate field `as`",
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
            "`refieldable` type aliases must alias a struct",
            "Target!{@__refield_alias",
        ),
        (
            quote! { unknown },
            &block,
            "`refieldable` takes no arguments on `impl` blocks",
            "implTarget{}",
        ),
        // The missing target is not reported, because the invalid argument may be what names
        // it.
        (quote! { as = 5 }, &alias, "expected identifier", "Assoc;"),
        (quote! { as = Self }, &alias, "`refieldable` type", "Assoc;"),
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
fn a_type_of_the_block_goes_to_the_macro_of_the_block() {
    for (Type, name) in [
        ("Self", "Self"),
        ("Self::Config", "Config"),
        ("<Self as Trait>::Config", "Config"),
    ] {
        assert_eq!(
            compact(call(parse_fixture(&format!("{Type} {{ ..raw }}"))).unwrap()),
            compact(parse_fixture(&format!(
                "__refield_self_requires_a_refieldable_impl! {{
                    {name}, ({Type}), {{ ..raw }}
                }}"
            )))
        );
    }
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

/// The struct literal has the last path. The compiler compares the others with it, also if they
/// consist of the same tokens, because the `$crate` in two of them can be different crates.
#[test]
fn every_path_is_compared_with_the_last_one() {
    for (paths, others) in [
        ("Sample", &[][..]),
        ("Alias, Sample", &["Alias"]),
        ("Sample, Sample", &["Sample"]),
        (
            "Alias, <Self as Build>::Own, Sample",
            &["Alias", "<Self as Build>::Own"],
        ),
    ] {
        let input = format!("Sample, Sample, check, [], ({paths}), {{}}");
        let output = compact(construct(parse_fixture(&input)).unwrap());
        assert_eq!(output.matches("Sample::check(").count(), 1, "`{output}`");
        let values = others
            .iter()
            .map(|Other| format!("({Other}::check::<()>(::core::marker::PhantomData)).0"))
            .collect::<Vec<_>>()
            .join(",");
        let compared = format!("match[__refield_base.0,{values}]").replace(' ', "");
        assert!(output.contains(&compared), "`{compared}`: `{output}`");
    }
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
    let targets = schema.fields.iter().map(|field| compact(&field.member));
    // The names are always raw, so they mean the same field in every edition.
    assert_eq!(targets.collect::<Vec<_>>(), ["r#value", "r#other"]);
    assert_eq!(rule(&file, "value"), "ref __refield_default_value");
    assert_eq!(rule(&file, "other"), "move default");
}

// -----------------------------------------------------------------------
// The statements in front of the struct literal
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
        output.matches("PhantomData ;").count(),
        1,
        "one `PhantomData` construction per expansion: `{output}`"
    );

    // A value is bound to a variable in the same block.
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
    let carrier = quote! { struct __cb(#[allow(lint)] _0, _2); };
    assert_eq!(
        compact(prepare(carrier).expect("the carrier is prepared")),
        "macro_rules!__cb{($next:ident$($request:tt)*)=>{$crate::$next!{[_0,_2],$($request)*}};}"
    );
}

#[test]
fn an_unread_name_is_only_mentioned_in_dead_code() {
    let output = construct(construct_input(quote! { value: 1, other: 2, ..raw }))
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

/// Returns the position of each string in `needles` in the code that is generated for `body`.
fn expanded_position(body: TokenStream, needles: &[&str]) -> Vec<usize> {
    let output = construct(construct_input(body))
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
    // A source that is written first is read before the written fields.
    let positions = expanded_position(quote! { raw.., other: 1 }, &["(raw) . value", "other : 1"]);
    assert!(positions[0] < positions[1], "{positions:?}");

    // A name that is written last is read after the written fields.
    let positions = expanded_position(quote! { other: 1, ..raw }, &["(raw) . value", "other : 1"]);
    assert!(positions[0] > positions[1], "{positions:?}");

    // A value that is written first is bound to a variable in front of the literal.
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
            Sample,
            Sample,
            check,
            [ { value, (false), (#default), false } ],
            (Sample), { value: #value, ..raw }
        })
        .expect("the construction expands")
        .to_string()
    };
    // In Rust 2024, a fragment `$value:expr` can be `_`. It is in a group without visible
    // delimiters.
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
    // A `_` inside of a value is not replaced.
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
        // Without written fields, a value can also be written last. `..make_raw()` means the
        // same as `make_raw()..` then.
        quote! { ..make_raw() },
        quote! { ..Raw { value: 1, other: 2 } },
    ] {
        construct(construct_input(body.clone()))
            .unwrap_or_else(|err| panic!("`{body}` should construct: {err}"));
    }
}

#[test]
fn a_name_is_read_in_place_and_an_operation_runs_once() {
    let expand = |body| {
        let expanded = construct(construct_input(body)).expect("the source is accepted");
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
            construct(construct_input(body)),
            "a value source cannot follow written fields; write it first as `source..`",
        );
    }
}

#[test]
fn construct_rejects_misplaced_or_repeated_sources() {
    assert_error(
        construct(construct_input(quote! { other: 1, raw.. })),
        "`source..` must be the first entry in the body",
    );
    assert_error(
        construct(construct_input(quote! { raw.., ..raw })),
        "the source is already written first as `source..`",
    );
    assert_error(
        construct(construct_input(quote! { raw.., other: 1, ..raw })),
        "the source is already written first as `source..`",
    );
}

#[test]
fn an_attributed_construction_keeps_the_source_position() {
    let output = construct(construct_input(quote! {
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
        output.contains("(# [cfg (all ())] _0) ;"),
        "`rustc` only sees the attributes: `{output}`"
    );

    let request = construct_input(quote! { make_raw().., #[cfg(all())] other: 2 });
    let rendered = prepared(quote! { [_0], #request })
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
// Visibility of the generated methods
// -----------------------------------------------------------------------

#[test]
fn every_generated_method_is_public() {
    let file = derive_file(quote! {
        struct Sample {
            #[refield(default = 1)]
            a: u8,
            #[refield(default = 2)]
            pub(super) b: u8,
        }
    });
    let methods = impl_methods(derived_impl(&file));
    assert_eq!(methods.len(), 3);
    for method in methods {
        assert!(matches!(method.vis, syn::Visibility::Public(_)));
    }
}

#[test]
fn a_generated_method_allows_no_lint() {
    // The body of a method that returns a default is code of the user, where the lints that the
    // user enables have to work. An `allow` would also be an error (E0453) in code that forbids
    // the lint. The compiler does not check the signatures for private types, because a macro
    // has generated them.
    let file = derive_file(quote! {
        pub struct Sample {
            #[refield(default = Default::default())]
            pub value: u8,
        }
    });
    for method in impl_methods(derived_impl(&file)) {
        let method = compact(method);
        assert!(!method.contains("allow("), "`{method}`");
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
        attrs
            .iter()
            .map(|attr| compact(&attr.meta))
            .collect::<Vec<_>>()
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
// Unique names
// -----------------------------------------------------------------------

#[test]
fn companion_and_check_identifiers_are_unique_across_derives() {
    // The name ends in `__<hash>_<number>`. Returns the hash and the number.
    let suffix = |file: &syn::File| {
        let name = check_method(derived_impl(file)).sig.ident.to_string();
        let (hash, number) = name
            .strip_prefix("__refield_requires_the_struct__Duplicate__IN__")
            .and_then(|name| name.rsplit_once("__")?.1.rsplit_once('_'))
            .unwrap_or_else(|| panic!("`{name}`"));
        (hash.to_owned(), number.to_owned())
    };

    // The tokens and the positions are the same, so the hashes are the same, too. The number
    // behind the hash makes the difference.
    let tokens = quote! {
        struct Duplicate { value: u8 }
    };
    let files = [derive_file(tokens.clone()), derive_file(tokens)];
    let [(first, zero), (second, one)] = files.each_ref().map(suffix);
    assert_eq!(first, second);
    assert_eq!((zero.as_str(), one.as_str()), ("0", "1"));
    assert_eq!(first.len(), 16, "the hash has 64 bits: `{first}`");
    assert!(first.chars().all(|c| c.is_ascii_hexdigit()), "`{first}`");

    let [first, second] = files
        .each_ref()
        .map(|file| companion_macro_ident(file, "Duplicate"));
    assert_ne!(first, second);
    assert!(first.starts_with("__refield__Duplicate__IN__"));

    // The tokens are at different positions, so the hashes are different, and the number behind
    // each of them starts at zero.
    let [(first, zero), (second, one)] = [
        "struct Duplicate { value: u8 }\n",
        "\nstruct Duplicate { value: u8 }\n",
    ]
    .map(|source| suffix(&derive_file(parse_fixture(source))));
    assert_ne!(first, second);
    assert_eq!((zero.as_str(), one.as_str()), ("0", "0"));
}

/// A `macro_rules!` generates two structs in different crates. They have the same tokens at the
/// same positions, except for the tokens that the user passes to the macro. The number behind
/// the hash does not help, because it starts at zero in each crate. So the hash has to depend
/// on these positions.
#[test]
fn identifiers_distinguish_structs_generated_by_one_macro_rules_definition() {
    let generate = |argument: &str| {
        let Type = parse_fixture(argument);
        let file = derive_file(quote! {
            struct Generated { value: #Type }
        });
        [
            check_method(derived_impl(&file)).sig.ident.to_string(),
            companion_macro_ident(&file, "Generated"),
        ]
    };
    for (first, second) in generate("u8").iter().zip(&generate("\n    u8")) {
        // Both have the number zero, as if they were in two crates.
        let first = first.strip_suffix("_0").expect("a hash of its own");
        let second = second.strip_suffix("_0").expect("a hash of its own");
        assert_ne!(first, second);
    }
}

// -----------------------------------------------------------------------
// Strings in attributes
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

    // A default can be any expression, also a string. Elsewhere, a string is not read as code.
    assert_error(
        proc(quote! { as = "Target" }, &quote! { type Alias = Target; }),
        "expected identifier",
    );
}

// -----------------------------------------------------------------------
// Attributes of fields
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
    // Two keys in one attribute mean the same as each key in an attribute of its own.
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
fn a_default_in_parentheses_is_a_closure_without_parameters() {
    for (value, expected) in [
        (quote! { 1 }, "expected `||`"),
        (quote! { const { 1 } }, "expected `||`"),
        (quote! { |value| value }, "expected `||`"),
        (quote! {}, "expected `||`"),
        (quote! { where u8: Copy }, "expected `||`"),
        (quote! { where u8: Copy { 1 } }, "expected `||`"),
        (quote! { where u8: Copy || }, "expected an expression"),
        (quote! { || 1, || 2 }, "unexpected token"),
    ] {
        let message = derive_field_error(quote! { default(#value) });
        assert!(message.contains(expected), "`{value}`: {message}");
    }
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
    // The arguments of the field, and the expected `where` clause of the method that returns
    // the default, without the bound `Sized`.
    for (attribute, expected) in [
        (
            quote! { default(where T: Clone, U: Default || make()) },
            "whereT:Clone,U:Default,",
        ),
        (
            quote! { default(where T: Clone, || make(),) },
            "whereT:Clone,",
        ),
        (
            quote! { default(where for<'v> &'v T: Into<U>, 'static: 'static, || make()) },
            "wherefor<'v>&'vT:Into<U>,'static:'static,",
        ),
        (quote! { default(|| make()) }, "where"),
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
// The input of `refield!`
// -----------------------------------------------------------------------

#[test]
fn call_requires_a_brace_after_the_type_path() {
    assert_error(call(quote! { Target }), "expected `{` after type path");
    assert_error(
        call(quote! { Target as Schema }),
        "expected `{` after type path",
    );
}

// -----------------------------------------------------------------------
// Defaults that are `const`, and attributes of structs
// -----------------------------------------------------------------------

#[test]
fn a_default_is_const_if_it_is_a_const_block() {
    for (attribute, konst) in [
        (quote! { default = 1 }, false),
        (quote! { default = const { 1 } }, true),
        // There can be parentheses and braces around the `const` block, but no other code.
        (quote! { default = ({ const { 1 } }) }, true),
        (
            quote! { default(where u8: Make || const { u8::NEW }) },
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
    let keys = ["ref", "default(where T: Make || make())"];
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
// Number and position of errors
// -----------------------------------------------------------------------

/// Returns the tokens of `source`. They have a line and a column, which the tokens of `quote!`
/// do not have. A doc comment becomes an attribute, like in the input that the compiler passes
/// to a macro.
fn parse_fixture(source: &str) -> TokenStream {
    TokenStream::from_str(source).unwrap_or_else(|error| panic!("fixture should tokenize: {error}"))
}

/// A line, counted from one, and a column, counted from zero, like in
/// `proc_macro2::LineColumn`.
type Position = (usize, usize);

/// Returns the start of the first token and the end of the last token.
///
/// For the output of `syn::Error::to_compile_error`, this is the span of the error, because
/// `syn` puts the start of the span on the first token and the end on the last one.
fn token_span(tokens: &TokenStream) -> (Position, Position) {
    let all = tokens.clone().into_iter().collect::<Vec<_>>();
    let first = all.first().expect("a compile_error stream is never empty");
    let last = all.last().expect("a compile_error stream is never empty");
    let start = first.span().start();
    let end = last.span().end();
    ((start.line, start.column), (end.line, end.column))
}

/// Returns how many errors are combined in `error`.
fn error_count(error: &syn::Error) -> usize {
    error.clone().into_iter().count()
}

/// Returns the message of every error that is combined in `error`.
fn error_messages(error: &syn::Error) -> Vec<String> {
    error
        .clone()
        .into_iter()
        .map(|error| error.to_string())
        .collect()
}

/// Returns the span of every error that is combined in `error`.
fn error_spans(error: &syn::Error) -> Vec<(Position, Position)> {
    error
        .clone()
        .into_iter()
        .map(|error| token_span(&error.to_compile_error()))
        .collect()
}

#[test]
fn diagnostic_spans_point_at_the_offending_tokens() {
    // The code, the expected message, and the expected start and end of the span. The end is
    // the column behind the last character.
    let struct_cases: &[(&str, &str, (Position, Position))] = &[
        (
            "#[refield(unknown)]\nstruct Sample { value: u8 }\n",
            "Unknown field: `unknown`. Available values: `ref`",
            ((1, 10), (1, 17)),
        ),
        // A key that is only valid on a field. The error is at the key.
        (
            "#[refield(default)]\nstruct Sample { value: u8 }\n",
            "Unknown field: `default`. Available values: `ref`",
            ((1, 10), (1, 17)),
        ),
        // A key that is written twice. The error is at the second one.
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
        // An unknown key. The error is at the key.
        (
            "struct Sample {\n    #[refield(nonexistent)]\n    value: u8,\n}\n",
            "Unknown field: `nonexistent`. Available values: `default`, `ref`",
            ((2, 14), (2, 25)),
        ),
        // An invalid value. The error is at the value.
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
fn type_alias_diagnostic_spans() {
    let error = proc(
        TokenStream::new(),
        &parse_fixture("#[refield(ref)]\ntype Alias = Target;\n"),
    )
    .unwrap_err();
    assert_eq!(error_count(&error), 1);
    assert_eq!(
        error.to_string(),
        "Unknown field: `ref`. Available values: `as`"
    );
    assert_eq!(token_span(&error.to_compile_error()), ((1, 10), (1, 13)));
}

#[test]
fn type_alias_as_path_is_checked_at_the_alias() {
    for args in ["as = Self", "as = Self::Assoc", "as = Type::<T>::Assoc"] {
        let error = proc(
            parse_fixture(args),
            &parse_fixture("type Alias = <T as Trait>::Assoc;\n"),
        )
        .unwrap_err();
        assert_eq!(error_count(&error), 1);
        assert_eq!(
            error.to_string(),
            "`refieldable` type aliases must alias a struct or type alias path, \
            or specify `#[refieldable(as = Schema)]`"
        );
    }

    // The path of the companion macro has no generic arguments, even if the schema has some.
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
    // The arguments, the expected message, and the expected start and end of the span.
    for (args, expected, span) in [
        // If only the path in this type were read, it would be `Trait::Assoc`, which is
        // something else.
        (
            "as = <T as Trait>::Assoc",
            "`refieldable` type aliases must alias a struct or type alias path, \
            or specify `#[refieldable(as = Schema)]`",
            ((1, 5), (1, 24)),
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
        assert_eq!(rule(&file, field), "- __refield_invalid");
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
    // The attribute of the struct is invalid, and those of two fields are as well. All three
    // errors are reported, in the order of the code, and each of them once.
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

    assert_eq!(
        error_spans(&error),
        [((1, 10), (1, 24)), ((3, 14), (3, 27)), ((5, 19), (5, 22)),],
        "each diagnostic keeps the span of its own tokens"
    );
}

#[test]
fn multiple_field_errors_accumulate_without_duplicates() {
    // Two fields with an error each, which are reported in the order of the fields.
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
    assert_eq!(
        error_spans(&error),
        [((2, 19), (2, 28)), ((4, 14), (4, 21))]
    );
}

#[test]
fn unparsable_attributes_do_not_consume_following_attributes() {
    // The first attribute has a syntax error. The second one is still read. It is reported as
    // well, because it repeats the key of the first one.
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
    assert_eq!(error_spans(&error), [((1, 0), (1, 0)), ((2, 10), (2, 13))]);

    let error = derive(parse_fixture(
        "struct Sample {\n    #[refield(default = 1 +)]\n    #[refield(ref)]\n    value: u8,\n}\n",
    ))
    .unwrap_err();
    assert_eq!(error_count(&error), 1);
    assert_eq!(token_span(&error.to_compile_error()), ((1, 0), (1, 0)));
}

#[test]
fn call_diagnostic_spans() {
    let error = call(parse_fixture("Target")).unwrap_err();
    assert_eq!(error_count(&error), 1);
    assert_eq!(
        error.to_string(),
        "unexpected end of input, expected `{` after type path"
    );
    assert_eq!(token_span(&error.to_compile_error()), ((1, 0), (1, 0)));

    let error = call(parse_fixture("Target { ..raw } extra")).unwrap_err();
    assert_eq!(error_count(&error), 1);
    assert_eq!(error.to_string(), "unexpected token");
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

    let error = call(parse_fixture("Alias as Type::<T>::Assoc { ..raw }")).unwrap_err();
    assert!(
        error
            .to_string()
            .starts_with("associated types require an explicit schema"),
    );
    assert_eq!(token_span(&error.to_compile_error()), ((1, 9), (1, 25)));
}

#[test]
fn nothing_can_follow_a_source_at_the_end() {
    for body in ["..source,", "..source, extra: 1"] {
        let input = format!("Sample,\nSample, check,\n[],\n(Sample),\n{{ {body} }}\n");
        let error = construct(parse_fixture(&input)).unwrap_err();
        assert_eq!(error_count(&error), 1, "`{body}`");
        assert_eq!(
            error.to_string(),
            "cannot have a comma or fields after `..`",
            "`{body}`"
        );
        assert_eq!(
            token_span(&error.to_compile_error()),
            ((5, 10), (5, 11)),
            "`{body}`"
        );
    }
}

#[test]
fn the_entries_that_are_left_keep_their_attributes() {
    let request = construct_input(quote! {
        #[cfg(any())] value: 1,
        #[cfg_attr(all(), allow(lint))] other: 2,
    });
    let output =
        compact(prepared(quote! { [_1], #request }).expect("the construction is expanded"));
    assert!(
        output.contains("Sample{#[cfg_attr(all(),allow(lint))]other:2,}"),
        "`{output}`"
    );
    assert!(
        output.contains("Sample::check"),
        "the path is carried through: `{output}`"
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
// Bodies of the generated methods
// -----------------------------------------------------------------------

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
// Names that cannot be confused with others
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
fn the_names_of_all_generated_methods_are_unique() {
    let file = derive_file(quote! {
        struct Sample {
            #[refield(default = 1)]
            a: u8,
        }
    });
    let names = impl_methods(derived_impl(&file))
        .iter()
        .map(|method| method.sig.ident.to_string())
        .collect::<Vec<_>>();
    let [check, default] = &names[..] else {
        panic!("one method for the struct, and one for the default: `{names:?}`");
    };
    let id = check
        .strip_prefix("__refield_requires_the_struct__")
        .unwrap();
    // So the user can define a method `__refield_default_a`.
    assert_eq!(*default, format!("__refield_default_a__{id}"));
}

// -----------------------------------------------------------------------
// `Sized` is only required by the methods
// -----------------------------------------------------------------------

#[test]
fn check_requires_sized_but_the_struct_does_not() {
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
        .expect("`check` requires `Self: Sized`");
    assert!(
        compact(where_clause).contains("Self:::core::marker::Sized"),
        "got `{}`",
        where_clause.to_token_stream()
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
    let expected = "macro_rules!__refield_attributed{($($item:tt)*)=>{#[derive($crate::Refield)]$($item)*};}__refield_attributed!{#[refield(ref)]structSample{a:u8}}";
    assert_eq!(output, expected);

    let output = compact(derive(quote! { struct Sample { a: u8 } }).unwrap());
    for name in ["$crate::construct!", "$crate::companion!"] {
        assert!(output.contains(name), "`{output}`");
    }
    assert!(!output.contains("refield::"), "`{output}`");
}

// -----------------------------------------------------------------------
// Entries with `for<X>`
// -----------------------------------------------------------------------

/// Returns the fields that `entry` writes, for a struct with the fields `names`. The field
/// `own` has an entry of its own.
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
        // `a_a` does not fit: `a_` and `_a` would have to share the `_`.
        ("for<X> a_X_a: 1", &["a_a", "a_b_a"], &["a_b_a:1"]),
        // The field `own` has an entry of its own.
        ("for<X> X: 1", &["a", "own", "_b"], &["a:1", "_b:1"]),
        ("for<FIELD_NAME> a_FIELD_NAME: 1", &["a_b"], &["a_b:1"]),
        ("for<X> X", &["a", "b"], &["a", "b"]),
        // The text for `X` is not changed, even if it is a number.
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
        // Without `for`, `X` is a normal name.
        ("X: raw.X", &["a"], &["X:raw.X"]),
    ] {
        assert_eq!(written(entry, names), expected, "{entry}");
    }
}

#[test]
fn whole_words_of_identifiers_are_replaced() {
    for (value, name, expected) in [
        ("raw.old_X", "a", "raw.old_a"),
        ("raw.X_X.X_v2", "a_b", "raw.a_b_a_b.a_b_v2"),
        ("raw.r#X", "a", "raw.a"),
        // `X` stays in `Xyz` and `xX`, where it is a part of a word, and in a string.
        ("Xyz::MAX(xX, \"X\")", "a", "Xyz::MAX(xX,\"X\")"),
        // `X` is also replaced in groups and in the arguments of macros.
        (
            "{ let t_X = [f!(X, raw.X)]; t_X }",
            "a",
            "{lett_a=[f!(a,raw.a)];t_a}",
        ),
        ("raw.t.0.X", "a", "raw.t.0.a"),
        ("raw.X.0", "0", "raw.0.0"),
        // A keyword becomes a raw identifier, even if it is only a keyword in Rust 2024.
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
        // An error that depends on the schema is in a block, where the compiler expects an
        // expression.
        let output = match output.clone().into_iter().next() {
            Some(TokenTree::Group(block)) => block.stream(),
            _ => output,
        };
        let errors = compact(&output);
        assert_eq!(errors.matches("compile_error!").count(), 1, "`{errors}`");
        assert!(output.to_string().contains(expected), "`{output}`");
        assert_eq!(token_span(&output), span, "{body}");
    }

    // For `a_0x`, `X` would be `0x`, which is not a complete number.
    let schema = parse2(quote! { { a_0x, (false), (), false } }).unwrap();
    let entry = syn::parse_str::<Entry>("for<X> a_X: X").unwrap();
    assert_eq!(
        error_message(entry.fields(&schema, |_| false).map(|_| ())),
        "`0x` is neither a name nor a number"
    );

    // Every entry with an error is reported, but not an entry that has to be checked by the
    // compiler first, because it has a `cfg`.
    let output = construct(construct_input(quote! { for<X> a_X: 1, for<X> b_X: 1 })).unwrap();
    assert_eq!(compact(output).matches("compile_error!").count(), 2);
    let body = quote! { #[cfg(any())] for<X> a_X: 1 };
    let output = construct(construct_input(body)).unwrap();
    assert!(!compact(output).contains("compile_error!"));
}
