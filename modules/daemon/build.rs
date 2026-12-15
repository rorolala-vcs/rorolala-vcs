//! Build script: generate the entry points for the daemon's actions.
//!
//! Every action is an `impl Action for ...` under `src/actions`, and each one needs the
//! same two entry points: an `async` one over `proc_action`, and a blocking one to
//! export, because `#[lazyffi]` cannot export an `async fn`. They are generated from the
//! impls themselves rather than written out per action, so adding an action is adding
//! one file.
//!
//! The impls are read with `syn`, which sees exactly what a reader sees: `type Input`
//! and `type Output` are taken as written, and every other shape, generics, an
//! `impl` that is not of `Action`, is left alone rather than guessed at.
//!
//! An action that declares `EXPORT = false` is internal: the daemon's registry and negotiated API
//! table still carry it, so another action or a Rust caller reaches it by id, while no blocking C
//! entry point is generated for it and the published C ABI does not grow.
//!
//! An input that is a tuple is spread over one parameter per element, because that is what
//! a caller would have written out by hand: `type Input = (String, i32)` gives
//! `name: String, value: i32`. The names come from the input's own doc comments, one list
//! item per parameter, `- name: String`, and fall back to `p0`, `p1`, and so on where there is
//! none. A single value takes its name from the action's own `process`, which already named
//! it (`name` in `async fn process(name: OnlyWorkspace<Self::Input>, ...)`) because that is
//! the name the action uses for it everywhere else; a method that does not name it plainly
//! falls back to `input`.
//!
//! What comes out is shaped by `tmpl/action_func.tmpl`, one arm per action, so the
//! wording of an entry point can be changed without touching this script.
//!
//! A parameter is spelled `<<<name>>>`. Where one stands for a generic argument, the
//! template writes its opening brackets straight onto the generic's own, as in
//! `Result<<<<output>>>`. Substitution is a plain string replacement, which finds the
//! delimiter from its second `<` on, so that run of angle brackets is deliberate: the
//! first one belongs to `Result`, the other three open the parameter.
//!
//! The file is written into the source tree, as `src/actions/action_func.rs`, and not
//! into `OUT_DIR`. The C header is generated from the sources, it expands no macros,
//! so an export the header generator cannot read is an export the header does not have.

use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::exit;

use just_template::Template;
use syn::{
    Attribute, Expr, ExprLit, Fields, FnArg, GenericArgument, ImplItem, ImplItemFn, Item,
    ItemStruct, Lit, Meta, Pat, PathArguments, Type, TypePath,
};

/// Where the actions are read from, relative to the manifest directory.
const ACTIONS_DIR: &str = "src/actions";

/// The template the entry points are rendered from, relative to the manifest directory.
const TEMPLATE: &str = "tmpl/action_func.tmpl";

/// The template the registry is rendered from, relative to the manifest directory.
const REGISTRY_TEMPLATE: &str = "tmpl/registry.tmpl";

/// The template's implementation block, which is repeated once per action.
const ACTIONS_BLOCK: &str = "actions";

/// The file the entry points are written to, relative to the manifest directory.
const OUTPUT: &str = "src/action_func.rs";

/// The file the registry is written to, relative to the manifest directory.
const REGISTRY_OUTPUT: &str = "src/registry.rs";

/// The template the action files' module is rendered from, relative to the manifest
/// directory.
const MODULES_TEMPLATE: &str = "tmpl/mod.tmpl";

/// The file the module declaring the action files is written to, relative to the manifest
/// directory.
const MODULES_OUTPUT: &str = "src/actions/mod.rs";

/// The file the preference schema is read from, relative to the manifest directory.
const PREFERENCE_SOURCE: &str = "src/preference.rs";

/// The file the preference schema is written to, relative to the manifest directory.
const PREFERENCE_OUTPUT: &str = "src/preference_schema.rs";

/// The trait an action implements, matched by the last segment of its path.
const ACTION_TRAIT: &str = "Action";

/// The associated constant an action declares its id in.
const ACTION_ID: &str = "ID";

/// The associated constant an action declares the API it belongs to in.
const ACTION_API: &str = "API";

/// The associated constant an action declares which version of its API it is in.
const ACTION_VERSION: &str = "VERSION";

/// The associated constant an action declares whether the C ABI exports an entry point for it.
///
/// An action that leaves it out is exported, which is every action of the published C ABI. One
/// that declares `false` is internal: other actions and Rust callers still reach it by id, and no
/// blocking entry point is generated for it.
const ACTION_EXPORT: &str = "EXPORT";

/// The method an action carries its behavior out in.
const ACTION_PROCESS: &str = "process";

/// The wrapper the input arrives in, matched by the last segment of its path.
const ONLY_WORKSPACE: &str = "OnlyWorkspace";

fn main() {
    println!("cargo:rerun-if-changed={ACTIONS_DIR}");
    println!("cargo:rerun-if-changed={TEMPLATE}");
    println!("cargo:rerun-if-changed={REGISTRY_TEMPLATE}");
    println!("cargo:rerun-if-changed={MODULES_TEMPLATE}");
    println!("cargo:rerun-if-changed={PREFERENCE_SOURCE}");
    println!("cargo:rerun-if-changed=build.rs");

    // UNWRAP: cargo sets `CARGO_MANIFEST_DIR` for every build script it runs, so the variable is
    // a build-script contract rather than a runtime input.
    let manifest = PathBuf::from(
        env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR for build scripts"),
    );
    let directory = manifest.join(ACTIONS_DIR);

    let mut action_files = match fs::read_dir(&directory) {
        Ok(entries) => entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|extension| extension == "rs"))
            // A draft parks itself under `__`, the way `.gitignore` says. A draft holds an
            // `impl Action` the module tree does not have, and an entry point generated
            // for it would be an entry point into nothing.
            .filter(|path| {
                !path
                    .file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with("__"))
            })
            .filter(|path| path != &manifest.join(OUTPUT))
            .filter(|path| path != &manifest.join(REGISTRY_OUTPUT))
            .filter(|path| path != &manifest.join(MODULES_OUTPUT))
            .collect::<Vec<_>>(),
        Err(error) => fail(&format!("reading {}: {error}", directory.display())),
    };
    action_files.sort();

    let mut actions = Vec::new();
    let mut modules = Vec::new();
    for path in action_files {
        let found = actions_in(&path).unwrap_or_else(|error| fail(&error));

        let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
            fail(&format!("{}: the file name is not text", path.display()));
        };
        // Every file under the actions directory is a module of it, whether or not it declares an
        // action: what the action side needs that is not an action lives beside them, a primitive
        // an action is built from, say, and declaring it is what lets it be reached. Only an
        // action gets entry points, so a file that declares none contributes nothing to the two
        // generated files.
        modules.push(stem.to_owned());

        actions.extend(found);
    }

    if let Err(error) = ensure_unique_ids(&actions) {
        fail(&error);
    }
    if let Err(error) = ensure_unique_api_versions(&actions) {
        fail(&error);
    }
    actions.sort_by_key(|action| action.id);

    for (template, output) in [(TEMPLATE, OUTPUT), (REGISTRY_TEMPLATE, REGISTRY_OUTPUT)] {
        write_if_changed(
            &manifest.join(output),
            &render(&manifest, template, &actions),
        );
    }

    write_if_changed(
        &manifest.join(MODULES_OUTPUT),
        &render_modules(&manifest, &modules),
    );

    let preference = preference_schema(&manifest).unwrap_or_else(|error| fail(&error));
    write_if_changed(&manifest.join(PREFERENCE_OUTPUT), &preference);
}

/// One action, as its `impl Action for ...` block spells it.
struct Action {
    /// The id it declares: the slot it takes, and the name a caller reaches it by.
    id: u16,
    /// The API this action is one version of.
    api: String,
    /// Which version of that API it is.
    version: u16,
    /// Whether the C ABI exports a blocking entry point for this action.
    export: bool,
    /// The implementing type, as written.
    type_name: String,
    /// The parameters the entry points take for the action's input, as a signature spells
    /// them: one parameter holding a single input, or one parameter per element of a tuple.
    params: String,
    /// What the entry points hand on for that input: the parameter, or a tuple of them.
    argument: String,
    /// The same, spelled as the arguments of a call, the names alone, since a call that
    /// takes the parameters one by one is handed the names and not a tuple.
    call_args: String,
    /// What the blocking entry point takes for its input, when it differs from what the
    /// `async` one takes. A request a C caller fills is borrowed for the call, while the
    /// `async` entry point takes the value the action runs on.
    request_params: String,
    /// The arguments the blocking entry point hands on, which may build an owned value out
    /// of the borrowed request.
    request_args: String,
    /// What the action yields, as written.
    output: String,
}

impl Action {
    /// The stem the entry points are named after: the type's name without its `Action`
    /// prefix, in snake case, so `ActionHandshake` gives `handshake`.
    fn stem(&self) -> String {
        let bare = self
            .type_name
            .strip_prefix("Action")
            .unwrap_or(&self.type_name);

        snake_case(bare)
    }
}

/// Reads one file and returns the actions its `impl Action` blocks declare.
fn actions_in(path: &Path) -> Result<Vec<Action>, String> {
    let source =
        fs::read_to_string(path).map_err(|error| format!("reading {}: {error}", path.display()))?;
    let file =
        syn::parse_file(&source).map_err(|error| format!("parsing {}: {error}", path.display()))?;

    file.items
        .iter()
        .filter_map(|item| action_of(item, &file).transpose())
        .map(|action| action.map_err(|error| format!("{}: {error}", path.display())))
        .collect()
}

/// The type an action's C request takes, when the file declares one.
///
/// A request is the struct the file declares as `<Action>Request`, or a type alias of that
/// name when the request is a list of records, which crosses as a slice rather than a
/// struct. Naming it is what lets the blocking entry point take the request a C caller
/// fills while the `async` one still takes what the action runs on; a file that declares
/// none keeps the input's own shape, as every entry point did before.
fn request_type(file: &syn::File, type_name: &str) -> Option<Type> {
    let bare = type_name.strip_prefix("Action").unwrap_or(type_name);
    let wanted = format!("{bare}Request");

    for item in &file.items {
        match item {
            Item::Struct(item) if item.ident == wanted => {
                return syn::parse_str::<Type>(&wanted).ok();
            }
            Item::Type(item) if item.ident == wanted => return Some((*item.ty).clone()),
            _ => {}
        }
    }

    None
}

/// The action one item declares, if the item is an `impl Action for ...`.
///
/// An item that is not an `impl` of `Action`, an impl of another trait, a function, a
/// type, yields `None`, so a file can hold whatever else it likes. An `impl Action` that
/// cannot be read is an error instead: leaving it out would leave an action out of the
/// registry without saying so.
fn action_of(item: &Item, file: &syn::File) -> Result<Option<Action>, String> {
    let Item::Impl(item) = item else {
        return Ok(None);
    };

    let Some((trait_path, _)) = &item.trait_ else {
        return Ok(None);
    };
    if trait_path
        .segments
        .last()
        .is_none_or(|segment| segment.ident != ACTION_TRAIT)
    {
        return Ok(None);
    }

    let type_name = plain_name(&item.self_ty)
        .ok_or_else(|| "an action is implemented for a plain type name".to_owned())?;

    // The name the action's own `process` gives its input, if it names it: a single input is
    // the action's to speak for, and it already speaks for it where it is used.
    let named = item.items.iter().find_map(|item| match item {
        ImplItem::Fn(method) if method.sig.ident == ACTION_PROCESS => process_input_name(method),
        _ => None,
    });

    let mut id = None;
    let mut api = None;
    let mut version = None;
    let mut export = true;
    let mut input = None;
    let mut output = None;
    for item in &item.items {
        match item {
            ImplItem::Const(associated) if associated.ident == ACTION_ID => {
                id = Some(action_id(&associated.expr)?);
            }
            ImplItem::Const(associated) if associated.ident == ACTION_API => {
                api = Some(action_api(&associated.expr)?);
            }
            ImplItem::Const(associated) if associated.ident == ACTION_VERSION => {
                version = Some(action_version(&associated.expr)?);
            }
            ImplItem::Const(associated) if associated.ident == ACTION_EXPORT => {
                export = action_export(&associated.expr)?;
            }
            ImplItem::Type(associated) => match associated.ident.to_string().as_str() {
                "Input" => input = Some((&associated.ty, &associated.attrs)),
                "Output" => output = Some(render_type(&associated.ty)?),
                _ => {}
            },
            _ => {}
        }
    }

    let id = id.ok_or_else(|| format!("`{type_name}` declares no `{ACTION_ID}`"))?;
    let api = api.ok_or_else(|| format!("`{type_name}` declares no `{ACTION_API}`"))?;
    let version = version.unwrap_or(1);
    let (ty, attributes) = input.ok_or_else(|| format!("`{type_name}` declares no `Input`"))?;
    let (params, argument, call_args) = input_parameters(ty, attributes, named.as_deref())?;
    // An action that reads nothing still hands `()` to `proc_action`; the entry points take no
    // parameter for it, so only the call carries it.
    let argument = if params.is_empty() {
        "()".to_owned()
    } else {
        argument
    };
    let (request_params, request_args) = match request_type(file, &type_name) {
        Some(request) => request_parameters(&request, ty, attributes)?,
        None => (params.clone(), call_args.clone()),
    };
    let output = output.ok_or_else(|| format!("`{type_name}` declares no `Output`"))?;

    Ok(Some(Action {
        id,
        api,
        version,
        export,
        type_name,
        params: parameter_line(&params),
        argument: argument_suffix(&argument),
        call_args: argument_suffix(&call_args),
        request_params: parameter_line(&request_params),
        request_args: argument_suffix(&request_args),
        output,
    }))
}

/// Lays one parameter list into the signature: a line of its own with its trailing comma, or
/// nothing at all when there is no input.
fn parameter_line(params: &str) -> String {
    if params.is_empty() {
        String::new()
    } else {
        format!("    {params},\n")
    }
}

/// Lays one argument list into a call, after the arguments every entry point already hands on.
fn argument_suffix(arguments: &str) -> String {
    if arguments.is_empty() {
        String::new()
    } else {
        format!(", {arguments}")
    }
}

/// How an action's input is handed to its entry points: the parameters to take, the value to
/// pass on, and the same value spelled as the arguments of a call.
///
/// A tuple of two or more is spread over one parameter per element, so a caller names each
/// part rather than building a tuple to hand over. A single value, and a one-element tuple,
/// which is one value wearing brackets, takes one parameter holding the whole input. The
/// names are the ones the input's doc comments hint at, then the action's own name for it
/// (`named`), and the fallbacks otherwise.
fn input_parameters(
    ty: &Type,
    attributes: &[Attribute],
    named: Option<&str>,
) -> Result<(String, String, String), String> {
    let hints = hint_names(attributes);

    // An action that reads nothing declares `()`, and then neither entry point takes an input
    // at all rather than taking an empty one.
    if let Type::Tuple(tuple) = ty
        && tuple.elems.is_empty()
    {
        return Ok((String::new(), String::new(), String::new()));
    }

    if let Type::Tuple(tuple) = ty
        && tuple.elems.len() > 1
    {
        let mut parameters = Vec::new();
        let mut arguments = Vec::new();
        for (index, element) in tuple.elems.iter().enumerate() {
            let name = hints
                .get(index)
                .cloned()
                .unwrap_or_else(|| format!("p{index}"));

            parameters.push(format!("{name}: {}", render_type(element)?));
            arguments.push(name);
        }

        let call_args = arguments.join(", ");

        return Ok((parameters.join(", "), format!("({call_args})"), call_args));
    }

    let name = hints
        .first()
        .map(String::as_str)
        .or(named)
        .unwrap_or("input")
        .to_owned();

    Ok((format!("{name}: {}", render_type(ty)?), name.clone(), name))
}

/// How a request a C caller fills is taken by the blocking entry point.
///
/// The request is borrowed for the call, as every other request crossing the C ABI is, so
/// the entry point takes a `&T` the caller fills and keeps. The `async` entry point still
/// takes the value the action runs on, so what this returns is the borrowed parameters
/// beside the arguments that build that value out of them.
///
/// A request that is a tuple is spread over one parameter per element, as an input is, and
/// a `Vec` element crosses as a slice: C passes a pointer and a count, and the element's
/// own input conversion reads each record. The names come from the request's doc comments
/// the way an input's do.
fn request_parameters(
    request: &Type,
    input: &Type,
    attributes: &[Attribute],
) -> Result<(String, String), String> {
    let hints = hint_names(attributes);

    if let Type::Tuple(tuple) = request
        && tuple.elems.len() > 1
    {
        let mut parameters = Vec::new();
        let mut arguments = Vec::new();
        for (index, element) in tuple.elems.iter().enumerate() {
            let name = hints
                .get(index)
                .cloned()
                .unwrap_or_else(|| format!("p{index}"));

            parameters.push(format!("{name}: {}", render_request_type(element)?));
            arguments.push(request_argument(element, &name));
        }

        return Ok((parameters.join(", "), arguments.join(", ")));
    }

    let name = "request".to_owned();
    let borrowed = if vec_element(request).is_some() {
        format!("{name}: {}", render_request_type(request)?)
    } else {
        format!("{name}: &{}", render_type(request)?)
    };

    // A request that is the input itself is cloned as it is; one the action reads into a
    // value of its own is turned into that value, which the action's own `From` states.
    let argument = if render_type(request)? == render_type(input)? {
        format!("{name}.clone()")
    } else {
        format!("{name}.clone().into()")
    };

    Ok((borrowed, argument))
}

/// Renders one request parameter's type: a list of records crosses as a slice, since C
/// passes the first element and a count, and anything else is its own type.
fn render_request_type(ty: &Type) -> Result<String, String> {
    if let Some(element) = vec_element(ty) {
        return Ok(format!("&[{}]", render_type(element)?));
    }

    render_type(ty)
}

/// The argument the blocking entry point hands on for one request parameter.
///
/// A slice is copied into the owned list the `async` entry point takes, and anything else
/// is handed on as it is.
fn request_argument(ty: &Type, name: &str) -> String {
    if vec_element(ty).is_some() {
        format!("{name}.to_vec()")
    } else {
        name.to_owned()
    }
}

/// The element of a `Vec<T>`, when `ty` is one.
fn vec_element(ty: &Type) -> Option<&Type> {
    let Type::Path(TypePath {
        qself: None, path, ..
    }) = ty
    else {
        return None;
    };
    let segment = path.segments.last()?;
    if segment.ident != "Vec" {
        return None;
    }
    let PathArguments::AngleBracketed(arguments) = &segment.arguments else {
        return None;
    };
    arguments.args.iter().find_map(|argument| match argument {
        GenericArgument::Type(ty) => Some(ty),
        _ => None,
    })
}

/// The name an action's `process` gives its input, if it names it.
///
/// The first parameter is the input, the trait spells it so, and an action that names it
/// names it for a caller too. A parameter that is not the wrapped input, or not a plain name,
/// says nothing, and the fallback stands.
fn process_input_name(method: &ImplItemFn) -> Option<String> {
    let FnArg::Typed(parameter) = method.sig.inputs.first()? else {
        return None;
    };

    if !wraps_input(&parameter.ty) {
        return None;
    }

    let Pat::Ident(name) = parameter.pat.as_ref() else {
        return None;
    };

    Some(name.ident.to_string())
}

/// Whether `ty` is the input as the trait wraps it: `OnlyWorkspace<...>`.
fn wraps_input(ty: &Type) -> bool {
    let Type::Path(TypePath { path, .. }) = ty else {
        return false;
    };

    path.segments
        .last()
        .is_some_and(|segment| segment.ident == ONLY_WORKSPACE)
}

/// The parameter names an input's doc comments hint at, in order.
///
/// Only a list item says anything, a line that is `- name: Type`, and only the name half is
/// read: what a parameter *is* comes from the tuple itself, and a hint that disagreed with it
/// could only mislead. The prose around the list is ignored, so a description can be written
/// the usual way.
fn hint_names(attributes: &[Attribute]) -> Vec<String> {
    let mut names = Vec::new();

    for attribute in attributes {
        if !attribute.path().is_ident("doc") {
            continue;
        }

        let Meta::NameValue(name_value) = &attribute.meta else {
            continue;
        };
        let Expr::Lit(ExprLit {
            lit: Lit::Str(text),
            ..
        }) = &name_value.value
        else {
            continue;
        };

        for line in text.value().lines() {
            let Some(item) = line.trim().strip_prefix('-') else {
                continue;
            };
            let Some((name, _)) = item.split_once(':') else {
                continue;
            };

            let name = name.trim();
            if !name.is_empty() {
                names.push(name.to_owned());
            }
        }
    }

    names
}

/// The id an action declares, as the number the registry is laid out by.
///
/// Only a number is read: an id computed somewhere else is not something a registry can be
/// laid out by, and saying so beats laying one out around a guess.
fn action_id(expression: &Expr) -> Result<u16, String> {
    let Expr::Lit(ExprLit {
        lit: Lit::Int(literal),
        ..
    }) = expression
    else {
        return Err(format!("`{ACTION_ID}` must be a number"));
    };

    literal
        .base10_parse::<u16>()
        .map_err(|error| format!("`{ACTION_ID}` is not a `u16`: {error}"))
}

/// The API name an action declares.
fn action_api(expression: &Expr) -> Result<String, String> {
    let Expr::Lit(ExprLit {
        lit: Lit::Str(literal),
        ..
    }) = expression
    else {
        return Err(format!("`{ACTION_API}` must be a string"));
    };

    Ok(literal.value())
}

/// The API version an action declares.
fn action_version(expression: &Expr) -> Result<u16, String> {
    let Expr::Lit(ExprLit {
        lit: Lit::Int(literal),
        ..
    }) = expression
    else {
        return Err(format!("`{ACTION_VERSION}` must be a number"));
    };

    literal
        .base10_parse::<u16>()
        .map_err(|error| format!("`{ACTION_VERSION}` is not a `u16`: {error}"))
}

/// Whether an action declares that the C ABI exports an entry point for it.
///
/// Only a `bool` literal is read: whether an action is part of the published C ABI is a fact about
/// the action that a reader sees in its `impl`, not a value computed elsewhere.
fn action_export(expression: &Expr) -> Result<bool, String> {
    let Expr::Lit(ExprLit {
        lit: Lit::Bool(literal),
        ..
    }) = expression
    else {
        return Err(format!("`{ACTION_EXPORT}` must be a `bool`"));
    };

    Ok(literal.value)
}

/// The name of a plain path type: no qualification, no generics.
fn plain_name(ty: &Type) -> Option<String> {
    let Type::Path(TypePath {
        qself: None, path, ..
    }) = ty
    else {
        return None;
    };

    let segment = path.segments.last()?;
    if path.segments.len() != 1 || !matches!(segment.arguments, PathArguments::None) {
        return None;
    }

    Some(segment.ident.to_string())
}

/// Renders a type the way it was written, so the generated signature can name it.
///
/// Only the shapes a signature realistically holds are understood; anything else is
/// reported rather than guessed at, since a wrong rendering would be a wrong signature.
fn render_type(ty: &Type) -> Result<String, String> {
    match ty {
        Type::Path(type_path) => {
            if type_path.qself.is_some() {
                return Err("a qualified path is not supported".to_owned());
            }

            render_path(&type_path.path)
        }
        Type::Reference(reference) => {
            let mutability = reference.mutability.map_or("", |_| "mut ");
            Ok(format!("&{mutability}{}", render_type(&reference.elem)?))
        }
        Type::Slice(slice) => Ok(format!("[{}]", render_type(&slice.elem)?)),
        Type::Tuple(tuple) => {
            let elements = tuple
                .elems
                .iter()
                .map(render_type)
                .collect::<Result<Vec<_>, _>>()?;

            if let [single] = elements.as_slice() {
                return Ok(format!("({single},)"));
            }

            Ok(format!("({})", elements.join(", ")))
        }
        _ => Err("this type shape is not supported".to_owned()),
    }
}

/// Renders a path, with whatever generic arguments its segments carry.
fn render_path(path: &syn::Path) -> Result<String, String> {
    let mut rendered = String::new();
    if path.leading_colon.is_some() {
        rendered.push_str("::");
    }

    for (index, segment) in path.segments.iter().enumerate() {
        if index > 0 {
            rendered.push_str("::");
        }
        rendered.push_str(&segment.ident.to_string());

        if matches!(segment.arguments, PathArguments::None) {
            continue;
        }

        let PathArguments::AngleBracketed(arguments) = &segment.arguments else {
            return Err("parenthesized generic arguments are not supported".to_owned());
        };

        let arguments = arguments
            .args
            .iter()
            .map(|argument| match argument {
                GenericArgument::Type(ty) => render_type(ty),
                _ => Err("this generic argument is not supported".to_owned()),
            })
            .collect::<Result<Vec<_>, _>>()?;

        rendered.push('<');
        rendered.push_str(&arguments.join(", "));
        rendered.push('>');
    }

    Ok(rendered)
}

/// Renders one generated file from its template, with one arm per action.
///
/// Each arm is handed the action's four names, so the template decides where they go;
/// a template that cannot expand, its blocks do not pair up, stops the build rather
/// than writing out a file that is only half generated.
fn render(manifest: &Path, template: &str, actions: &[Action]) -> String {
    let path = manifest.join(template);
    let source = match fs::read_to_string(&path) {
        Ok(source) => source,
        Err(error) => fail(&format!("reading {}: {error}", path.display())),
    };

    let mut template = Template::from(source);
    // Which slot an action takes depends on every other action's id, so the rows are laid
    // out here: one arm per action cannot say where a hole goes.
    template.insert_param("rows".to_owned(), registry_rows(actions));
    template.insert_param("api_rows".to_owned(), api_rows(actions));

    let arms = template.add_impl(ACTIONS_BLOCK.to_owned());
    for action in actions {
        let mut arm = HashMap::from([
            ("type_name".to_owned(), action.type_name.clone()),
            ("stem".to_owned(), action.stem()),
            ("params".to_owned(), action.params.clone()),
            ("argument".to_owned(), action.argument.clone()),
            ("call_args".to_owned(), action.call_args.clone()),
            ("request_params".to_owned(), action.request_params.clone()),
            ("request_args".to_owned(), action.request_args.clone()),
            ("output".to_owned(), action.output.clone()),
        ]);

        // The template wraps the blocking entry point in a display block named `export`, so an
        // internal action only keeps the async entry point a Rust caller uses.
        if action.export {
            let _ = arm.insert("export".to_owned(), String::new());
        }

        arms.push(arm);
    }

    template.expand().map_or_else(
        || {
            fail(&format!(
                "expanding {}: its blocks do not pair up, or a block is nested",
                path.display()
            ))
        },
        |rendered| {
            // `expand` trims what it produces, so the newline a text file ends with is
            // put back here.
            rendered + "\n"
        },
    )
}

/// Renders the module that declares the action files, from its template.
///
/// It is what makes adding an action one file and nothing else: the declarations are read
/// off the directory rather than written by hand, so a file and its module cannot come
/// apart.
fn render_modules(manifest: &Path, modules: &[String]) -> String {
    let path = manifest.join(MODULES_TEMPLATE);
    let source = match fs::read_to_string(&path) {
        Ok(source) => source,
        Err(error) => fail(&format!("reading {}: {error}", path.display())),
    };

    let mut template = Template::from(source);
    template.insert_param("modules".to_owned(), module_declarations(modules));

    template.expand().map_or_else(
        || {
            fail(&format!(
                "expanding {}: its blocks do not pair up, or a block is nested",
                path.display()
            ))
        },
        |rendered| rendered + "\n",
    )
}

/// What each action file needs said about it: its module, and what that module exports.
///
/// A module is named after its file, so a file is reached by the name it was written under
/// rather than by the action inside it.
fn module_declarations(modules: &[String]) -> String {
    modules
        .iter()
        .map(|module| format!("mod {module};\npub use {module}::*;"))
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// Refuses two actions that claim one id.
///
/// The registry is laid out by id, so a repeated one would put an action where another
/// belongs. The build stops here, while both are still there to be seen.
fn ensure_unique_ids(actions: &[Action]) -> Result<(), String> {
    for (index, action) in actions.iter().enumerate() {
        if let Some(other) = actions[index + 1..]
            .iter()
            .find(|other| other.id == action.id)
        {
            return Err(format!(
                "`{}` and `{}` both claim id {}",
                action.type_name, other.type_name, action.id
            ));
        }
    }

    Ok(())
}

/// Refuses two actions that claim one API and version.
///
/// An API names the shape a caller asks for, and the version picks which action answers; two actions
/// under one name and version would leave the choice to whichever was read last.
fn ensure_unique_api_versions(actions: &[Action]) -> Result<(), String> {
    for (index, action) in actions.iter().enumerate() {
        if let Some(other) = actions[index + 1..]
            .iter()
            .find(|other| other.api == action.api && other.version == action.version)
        {
            return Err(format!(
                "`{}` and `{}` both claim API `{}` version {}",
                action.type_name, other.type_name, action.api, action.version
            ));
        }
    }

    Ok(())
}

/// The API table, one row per action, in name and version order.
///
/// It is what the exchange that agrees on an action is built from: a caller reads the rows for one
/// API and offers their versions, and the peer answers with the versions it knows.
fn api_rows(actions: &[Action]) -> String {
    let mut rows: Vec<(&str, u16, u16)> = actions
        .iter()
        .map(|action| (action.api.as_str(), action.version, action.id))
        .collect();
    rows.sort_unstable();

    rows.into_iter()
        .map(|(api, version, id)| format!("    (\"{api}\", {version}, {id}),"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The registry's rows, laid out by id.
///
/// The slot at `id` is the action that answers to it; a slot no action claims is `None`, so
/// a hole in the ids stays a hole rather than shifting what comes after it.
fn registry_rows(actions: &[Action]) -> String {
    let Some(last) = actions.last() else {
        return String::new();
    };

    let mut rows = Vec::new();
    for id in 0..=last.id {
        match actions.iter().find(|action| action.id == id) {
            Some(action) => rows.push(format!(
                "        std::option::Option::Some(std::boxed::Box::new({})),",
                action.type_name
            )),
            None => rows.push("        std::option::Option::None,".to_owned()),
        }
    }

    rows.join("\n")
}

/// Turns a type name into the snake case its entry points are named after.
fn snake_case(name: &str) -> String {
    let mut rendered = String::new();
    for (index, character) in name.char_indices() {
        if character.is_uppercase() && index > 0 {
            rendered.push('_');
        }
        rendered.extend(character.to_lowercase());
    }

    rendered
}

/// One section of the preference file, as `preference.rs` declares it.
struct PreferenceSection {
    /// The table's name, as the file writes it.
    key: String,
    /// The section's own documentation.
    description: String,
    /// The keys it holds.
    fields: Vec<PreferenceField>,
}

/// One key of the preference file, as `preference.rs` declares it.
struct PreferenceField {
    /// The key as the file writes it, `section.name`.
    key: String,
    /// The table it sits under.
    section: String,
    /// The `Preference` field that holds the section.
    section_field: String,
    /// The name it is written under inside that table.
    name: String,
    /// The field that reads and writes it.
    field: String,
    /// What it holds.
    kind: PreferenceValueKind,
    /// The lowest value a number may hold.
    minimum: f64,
    /// The highest value a number may hold.
    maximum: f64,
    /// What a text is edited with.
    editor: PreferenceEditorKind,
    /// The documentation written beside it.
    description: String,
}

/// The kinds a preference value may hold.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PreferenceValueKind {
    /// A `true` or `false`.
    Bool,
    /// An integer within a range.
    Integer,
    /// A decimal number within a range.
    Decimal,
    /// A string.
    String,
}

impl PreferenceValueKind {
    /// The variant it is written as in the generated schema.
    const fn variant(self) -> &'static str {
        match self {
            Self::Bool => "Bool",
            Self::Integer => "Integer",
            Self::Decimal => "Decimal",
            Self::String => "String",
        }
    }

    /// Whether the value is written without a fractional part.
    const fn integer(self) -> bool {
        matches!(self, Self::Integer)
    }

    /// The range a value of this kind holds when its field names none.
    const fn default_range(self) -> (f64, f64) {
        match self {
            Self::Bool | Self::String => (0.0, 0.0),
            Self::Integer => (0.0, 65535.0),
            Self::Decimal => (f64::MIN, f64::MAX),
        }
    }
}

/// What a string preference is edited with.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PreferenceEditorKind {
    /// A single line of text.
    Text,
    /// A file path.
    File,
    /// A directory path.
    #[allow(dead_code)]
    // No preference names a directory yet; the editor exists so a future key can.
    Directory,
}

impl PreferenceEditorKind {
    /// The variant it is written as in the generated schema.
    const fn variant(self) -> &'static str {
        match self {
            Self::Text => "Text",
            Self::File => "File",
            Self::Directory => "Directory",
        }
    }
}

/// Renders the preference schema from the fields and documentation under `src/preference.rs`.
///
/// The structs are read rather than restated: a key added to a section is a key of the schema, a
/// document written beside it is the sentence drawn for it, and a kind this generator cannot read
/// stops the build rather than leaving a key out of what a check or a window sees.
fn preference_schema(manifest: &Path) -> Result<String, String> {
    let path = manifest.join(PREFERENCE_SOURCE);
    let source = fs::read_to_string(&path)
        .map_err(|error| format!("reading {}: {error}", path.display()))?;
    let file =
        syn::parse_file(&source).map_err(|error| format!("parsing {}: {error}", path.display()))?;

    let preference = struct_named(&file, "Preference")
        .ok_or_else(|| format!("{}: no `Preference` struct", path.display()))?;

    let sections = preference_sections(&file, preference)
        .map_err(|error| format!("{}: {error}", path.display()))?;

    Ok(render_preference_schema(&sections))
}

/// The struct `file` declares under `name`.
fn struct_named<'a>(file: &'a syn::File, name: &str) -> Option<&'a ItemStruct> {
    file.items.iter().find_map(|item| match item {
        Item::Struct(item) if item.ident == name => Some(item),
        _ => None,
    })
}

/// The sections `Preference` declares, each with the keys its own struct declares.
fn preference_sections(
    file: &syn::File,
    preference: &ItemStruct,
) -> Result<Vec<PreferenceSection>, String> {
    let Fields::Named(fields) = &preference.fields else {
        return Err("`Preference` must have named fields".to_owned());
    };
    let rename = rename_all(&preference.attrs)?;
    let mut sections = Vec::new();

    for field in &fields.named {
        let Some(name) = field.ident.as_ref() else {
            continue;
        };
        let Some(type_name) = plain_name(&field.ty) else {
            return Err(format!("`{name}` must name a section type plainly"));
        };
        let section = struct_named(file, &type_name).ok_or_else(|| {
            format!("`{name}` names `{type_name}`, which the file does not declare")
        })?;

        let key = serde_name(&name.to_string(), rename.as_deref())?;
        let description = doc_text(&field.attrs);
        if description.is_empty() {
            return Err(format!("`{name}` has no documentation"));
        }

        let Fields::Named(keys) = &section.fields else {
            return Err(format!("`{type_name}` must have named fields"));
        };
        let key_rename = rename_all(&section.attrs)?;
        let mut rendered = Vec::new();

        for key_field in &keys.named {
            let Some(key_name) = key_field.ident.as_ref() else {
                continue;
            };
            let kind = value_kind(&key_field.ty)?;
            let field_name = key_name.to_string();
            let (minimum, maximum, editor) = preference_metadata(&field_name, kind);
            let key_description = doc_text(&key_field.attrs);
            if key_description.is_empty() {
                return Err(format!("`{type_name}.{key_name}` has no documentation"));
            }
            let leaf = serde_name(&key_name.to_string(), key_rename.as_deref())?;

            rendered.push(PreferenceField {
                key: format!("{key}.{leaf}"),
                section: key.clone(),
                section_field: name.to_string(),
                name: leaf,
                field: field_name,
                kind,
                minimum,
                maximum,
                editor,
                description: key_description,
            });
        }

        if rendered.is_empty() {
            return Err(format!("`{type_name}` declares no keys"));
        }

        sections.push(PreferenceSection {
            key,
            description,
            fields: rendered,
        });
    }

    if sections.is_empty() {
        return Err("`Preference` declares no sections".to_owned());
    }

    Ok(sections)
}

/// The kind a field holds, when the generator knows it.
fn value_kind(ty: &Type) -> Result<PreferenceValueKind, String> {
    match plain_name(ty).as_deref() {
        Some("bool") => Ok(PreferenceValueKind::Bool),
        Some("u16") => Ok(PreferenceValueKind::Integer),
        Some("f32" | "f64") => Ok(PreferenceValueKind::Decimal),
        Some("String") => Ok(PreferenceValueKind::String),
        Some(other) => Err(format!(
            "`{other}` is not a kind the preference schema knows"
        )),
        None => Err("a preference value must be a plain type".to_owned()),
    }
}

/// The ranges and editors a field's own type does not state.
///
/// Rust has no inert field attribute this build script could read, so a field whose kind needs a
/// narrower range or a picker is named here. A field not named takes its kind's default range and
/// the text editor.
const PREFERENCE_METADATA: &[(&str, f64, f64, PreferenceEditorKind)] = &[
    ("web_http_port", 1.0, 65535.0, PreferenceEditorKind::Text),
    ("web_style_override", 0.0, 0.0, PreferenceEditorKind::File),
];

/// The range and editor a field holds.
fn preference_metadata(field: &str, kind: PreferenceValueKind) -> (f64, f64, PreferenceEditorKind) {
    if let Some((_, minimum, maximum, editor)) =
        PREFERENCE_METADATA.iter().find(|(name, ..)| *name == field)
    {
        return (*minimum, *maximum, *editor);
    }

    let (minimum, maximum) = kind.default_range();

    (minimum, maximum, PreferenceEditorKind::Text)
}

/// The renaming rule a `#[serde(...)]` attribute names, if it names one.
fn rename_all(attributes: &[Attribute]) -> Result<Option<String>, String> {
    let mut found = None;

    for attribute in attributes {
        if !attribute.path().is_ident("serde") {
            continue;
        }

        let mut rule = None;
        attribute
            .parse_nested_meta(|meta| {
                if !meta.path.is_ident("rename_all") {
                    return Ok(());
                }
                let value = meta.value()?;
                let literal = value.parse::<syn::LitStr>()?;
                rule = Some(literal.value());
                Ok(())
            })
            .map_err(|error| format!("a `serde` attribute could not be read: {error}"))?;

        if rule.is_some() {
            found = rule;
            break;
        }
    }

    if let Some(rule) = &found
        && !matches!(rule.as_str(), "snake_case" | "kebab-case")
    {
        return Err(format!(
            "`rename_all = \"{rule}\"` is not a rule the preference schema knows"
        ));
    }

    Ok(found)
}

/// The name a field is written under, once its struct's renaming rule is applied.
fn serde_name(name: &str, rule: Option<&str>) -> Result<String, String> {
    match rule {
        None | Some("snake_case") => Ok(name.to_owned()),
        Some("kebab-case") => Ok(name.replace('_', "-")),
        Some(rule) => Err(format!(
            "`rename_all = \"{rule}\"` is not a rule the preference schema knows"
        )),
    }
}

/// The documentation written beside an item, as one line.
///
/// A doc comment wraps to the width of the source, while the sentence it carries is drawn in one
/// line wherever the schema is read, so the lines are joined by the space the wrap stood for.
fn doc_text(attributes: &[Attribute]) -> String {
    let mut lines = Vec::new();

    for attribute in attributes {
        if !attribute.path().is_ident("doc") {
            continue;
        }

        let Meta::NameValue(name_value) = &attribute.meta else {
            continue;
        };
        let Expr::Lit(ExprLit {
            lit: Lit::Str(text),
            ..
        }) = &name_value.value
        else {
            continue;
        };

        let line = text.value();
        let line = line.trim();
        if !line.is_empty() {
            lines.push(line.to_owned());
        }
    }

    lines.join(" ")
}

/// The call that reads a field's value, with its kind and range.
fn parser_call(field: &PreferenceField) -> String {
    match field.kind {
        PreferenceValueKind::Bool => "parse_bool(value)".to_owned(),
        PreferenceValueKind::Integer => {
            format!("parse_u16(value, {:?}, {:?})", field.minimum, field.maximum)
        }
        PreferenceValueKind::Decimal => {
            format!("parse_f64(value, {:?}, {:?})", field.minimum, field.maximum)
        }
        PreferenceValueKind::String => "parse_string(value)".to_owned(),
    }
}

/// The text of the generated schema.
fn render_preference_schema(sections: &[PreferenceSection]) -> String {
    let mut rendered = String::new();

    rendered.push_str(
        "// Generated by `build.rs` from the documentation under `src/preference.rs`.\n\
         // Do not edit: change the field and its documentation, or the generator, and this follows.\n\n",
    );

    rendered.push_str("/// The kind of value a key of the preference file holds.\n");
    rendered.push_str("#[derive(Debug, Clone, Copy, PartialEq, Eq)]\n");
    rendered.push_str("pub enum PreferenceKind {\n");
    rendered.push_str("    /// A `true` or `false`.\n");
    rendered.push_str("    Bool,\n");
    rendered.push_str("    /// A whole number.\n");
    rendered.push_str("    Integer,\n");
    rendered.push_str("    /// A decimal number.\n");
    rendered.push_str("    Decimal,\n");
    rendered.push_str("    /// A string.\n");
    rendered.push_str("    String,\n");
    rendered.push_str("}\n\n");

    rendered.push_str("/// What a string preference is edited with.\n");
    rendered.push_str("#[derive(Debug, Clone, Copy, PartialEq, Eq)]\n");
    rendered.push_str("pub enum PreferenceEditor {\n");
    rendered.push_str("    /// A single line of text.\n");
    rendered.push_str("    Text,\n");
    rendered.push_str("    /// A file path.\n");
    rendered.push_str("    File,\n");
    rendered.push_str("    /// A directory path.\n");
    rendered.push_str("    Directory,\n");
    rendered.push_str("}\n\n");

    rendered.push_str("impl PreferenceKind {\n");
    rendered.push_str("    /// What a value of this kind is, in the words a sentence uses.\n");
    rendered.push_str("    #[must_use]\n");
    rendered.push_str("    pub const fn name(self) -> &'static str {\n");
    rendered.push_str("        match self {\n");
    rendered.push_str("            Self::Bool => \"a boolean, `true` or `false`\",\n");
    rendered.push_str("            Self::Integer => \"a whole number\",\n");
    rendered.push_str("            Self::Decimal => \"a decimal number\",\n");
    rendered.push_str("            Self::String => \"a string\",\n");
    rendered.push_str("        }\n");
    rendered.push_str("    }\n\n");

    rendered.push_str("    /// The kind `value` is, when it is one the schema knows.\n");
    rendered.push_str("    #[must_use]\n");
    rendered.push_str("    pub const fn of(value: &toml::Value) -> Option<Self> {\n");
    rendered.push_str("        match value {\n");
    rendered.push_str("            toml::Value::Boolean(_) => Some(Self::Bool),\n");
    rendered.push_str("            toml::Value::Integer(_) => Some(Self::Integer),\n");
    rendered.push_str("            toml::Value::Float(_) => Some(Self::Decimal),\n");
    rendered.push_str("            toml::Value::String(_) => Some(Self::String),\n");
    rendered.push_str("            _ => None,\n");
    rendered.push_str("        }\n");
    rendered.push_str("    }\n");
    rendered.push_str("}\n\n");

    rendered
        .push_str("/// One section of the preference file, as the file and the schema know it.\n");
    rendered.push_str("#[derive(Debug, Clone, Copy)]\n");
    rendered.push_str("pub struct PreferenceSection {\n");
    rendered.push_str("    /// The table the keys are written under.\n");
    rendered.push_str("    pub key: &'static str,\n");
    rendered.push_str("    /// What the section's own documentation says about it.\n");
    rendered.push_str("    pub description: &'static str,\n");
    rendered.push_str("}\n\n");

    rendered.push_str("/// Every section, in the order the file declares them.\n");
    rendered.push_str("pub const PREFERENCE_SECTIONS: &[PreferenceSection] = &[\n");
    for section in sections {
        rendered.push_str("    PreferenceSection {\n");
        rendered.push_str(&format!("        key: {},\n", quoted(&section.key)));
        rendered.push_str(&format!(
            "        description: {},\n",
            quoted(&section.description)
        ));
        rendered.push_str("    },\n");
    }
    rendered.push_str("];\n\n");

    rendered.push_str("/// One key of the preference file, as the file and the schema know it.\n");
    rendered.push_str("#[derive(Debug, Clone, Copy)]\n");
    rendered.push_str("pub struct PreferenceKey {\n");
    rendered.push_str("    /// The key as it is written, `section.name`.\n");
    rendered.push_str("    pub key: &'static str,\n");
    rendered.push_str("    /// The table it sits under.\n");
    rendered.push_str("    pub section: &'static str,\n");
    rendered.push_str("    /// The name it is written under inside that table.\n");
    rendered.push_str("    pub name: &'static str,\n");
    rendered.push_str("    /// What it holds.\n");
    rendered.push_str("    pub kind: PreferenceKind,\n");
    rendered.push_str("    /// The lowest value a number may hold.\n");
    rendered.push_str("    pub minimum: f64,\n");
    rendered.push_str("    /// The highest value a number may hold.\n");
    rendered.push_str("    pub maximum: f64,\n");
    rendered.push_str("    /// Whether the value is written without a fractional part.\n");
    rendered.push_str("    pub integer: bool,\n");
    rendered.push_str("    /// What a text is edited with.\n");
    rendered.push_str("    pub editor: PreferenceEditor,\n");
    rendered.push_str("    /// What the field's own documentation says about it.\n");
    rendered.push_str("    pub description: &'static str,\n");
    rendered.push_str("}\n\n");

    rendered.push_str("/// Every key, in the order the sections and their fields are declared.\n");
    rendered.push_str("pub const PREFERENCE_SCHEMA: &[PreferenceKey] = &[\n");
    for section in sections {
        for field in &section.fields {
            rendered.push_str("    PreferenceKey {\n");
            rendered.push_str(&format!("        key: {},\n", quoted(&field.key)));
            rendered.push_str(&format!("        section: {},\n", quoted(&field.section)));
            rendered.push_str(&format!("        name: {},\n", quoted(&field.name)));
            rendered.push_str(&format!(
                "        kind: PreferenceKind::{},\n",
                field.kind.variant()
            ));
            rendered.push_str(&format!("        minimum: {:?},\n", field.minimum));
            rendered.push_str(&format!("        maximum: {:?},\n", field.maximum));
            rendered.push_str(&format!("        integer: {},\n", field.kind.integer()));
            rendered.push_str(&format!(
                "        editor: PreferenceEditor::{},\n",
                field.editor.variant()
            ));
            rendered.push_str(&format!(
                "        description: {},\n",
                quoted(&field.description)
            ));
            rendered.push_str("    },\n");
        }
    }
    rendered.push_str("];\n\n");

    rendered.push_str("/// The `true` or `false` `value` writes.\n");
    rendered.push_str("fn parse_bool(value: &str) -> Option<bool> {\n");
    rendered.push_str("    match value {\n");
    rendered.push_str("        \"true\" => Some(true),\n");
    rendered.push_str("        \"false\" => Some(false),\n");
    rendered.push_str("        _ => None,\n");
    rendered.push_str("    }\n");
    rendered.push_str("}\n\n");

    rendered.push_str("/// The whole number `value` writes, within `minimum` and `maximum`.\n");
    rendered.push_str("fn parse_u16(value: &str, minimum: f64, maximum: f64) -> Option<u16> {\n");
    rendered.push_str("    let value = value.parse::<u16>().ok()?;\n");
    rendered.push_str("    let number = f64::from(value);\n");
    rendered.push_str("    (number >= minimum && number <= maximum).then_some(value)\n");
    rendered.push_str("}\n\n");

    rendered.push_str("/// The decimal number `value` writes, within `minimum` and `maximum`.\n");
    rendered.push_str("#[allow(dead_code)]\n");
    rendered.push_str("// No preference is a decimal yet; the kind is ready for one.\n");
    rendered.push_str("fn parse_f64(value: &str, minimum: f64, maximum: f64) -> Option<f64> {\n");
    rendered.push_str("    let value = value.parse::<f64>().ok()?;\n");
    rendered.push_str(
        "    (value.is_finite() && value >= minimum && value <= maximum).then_some(value)\n",
    );
    rendered.push_str("}\n\n");

    rendered.push_str("/// The string `value` writes.\n");
    rendered.push_str("#[allow(clippy::unnecessary_wraps)]\n");
    rendered
        .push_str("// Every kind's parser has the same shape; a string cannot fail to parse.\n");
    rendered.push_str("fn parse_string(value: &str) -> Option<String> {\n");
    rendered.push_str("    Some(value.to_owned())\n");
    rendered.push_str("}\n\n");

    rendered.push_str("impl Preference {\n");
    rendered.push_str("    /// The value `key` holds, as it is written, or `None` when the schema does not name it.\n");
    rendered.push_str("    #[must_use]\n");
    rendered.push_str("    pub fn value(&self, key: &str) -> Option<String> {\n");
    rendered.push_str("        match key {\n");
    for field in sections.iter().flat_map(|section| &section.fields) {
        let value = if field.kind == PreferenceValueKind::String {
            format!("self.{}.{}.clone()", field.section_field, field.field)
        } else {
            format!("self.{}.{}.to_string()", field.section_field, field.field)
        };
        let arm = format!("            {} => Some({value}),\n", quoted(&field.key));
        // The generated file is committed, and `cargo fmt --check` reads it: an arm that would be
        // over the width a line may take is written the way the formatter would leave it.
        if arm.trim_end().len() > 100 {
            rendered.push_str(&format!("            {} => {{\n", quoted(&field.key)));
            rendered.push_str(&format!("                Some({value})\n"));
            rendered.push_str("            }\n");
        } else {
            rendered.push_str(&arm);
        }
    }
    rendered.push_str("            _ => None,\n");
    rendered.push_str("        }\n");
    rendered.push_str("    }\n\n");

    rendered.push_str("    /// Writes `value` into `key`.\n");
    rendered.push_str("    ///\n");
    rendered.push_str("    /// # Errors\n");
    rendered.push_str("    ///\n");
    rendered.push_str("    /// Returns [`PreferenceValueError::UnknownKey`] when the schema does not name `key`, and\n");
    rendered.push_str(
        "    /// [`PreferenceValueError::InvalidValue`] when `value` is not what the key holds.\n",
    );
    rendered.push_str(
        "    pub fn set_value(&mut self, key: &str, value: &str) -> Result<(), PreferenceValueError> {\n",
    );
    rendered.push_str("        match key {\n");
    for field in sections.iter().flat_map(|section| &section.fields) {
        rendered.push_str(&format!("            {} => {{\n", quoted(&field.key)));
        rendered.push_str(&format!(
            "                self.{}.{} = {}.ok_or_else(|| {{\n",
            field.section_field,
            field.field,
            parser_call(field)
        ));
        rendered.push_str("                    PreferenceValueError::InvalidValue {\n");
        rendered.push_str("                        key: key.to_owned(),\n");
        rendered.push_str("                        value: value.to_owned(),\n");
        rendered.push_str(&format!(
            "                        kind: PreferenceKind::{},\n",
            field.kind.variant()
        ));
        rendered.push_str("                    }\n");
        rendered.push_str("                })?;\n");
        rendered.push_str("            }\n");
    }
    rendered.push_str(
        "            _ => return Err(PreferenceValueError::UnknownKey(key.to_owned())),\n",
    );
    rendered.push_str("        }\n");
    rendered.push_str("        Ok(())\n");
    rendered.push_str("    }\n");
    rendered.push_str("}\n");

    rendered
}

/// A string as a Rust literal, escapes and all.
fn quoted(text: &str) -> String {
    format!("{text:?}")
}

/// Writes `contents` to `path`, unless it already says exactly that.
///
/// Rewriting a file that has not changed would give it a new timestamp, and the C header
/// generator watches the sources, so an unchanged file is left alone.
fn write_if_changed(path: &Path, contents: &str) {
    if fs::read_to_string(path).is_ok_and(|existing| existing == contents) {
        return;
    }

    if let Err(error) = fs::write(path, contents) {
        fail(&format!("writing {}: {error}", path.display()));
    }
}

/// Reports `message` to cargo and stops the build.
///
/// A build script can only speak to cargo through its directives, so the diagnostic is
/// forwarded line by line and the script then exits non-zero: a file that is only partly
/// generated must never be left behind as if it were whole.
fn fail(message: &str) -> ! {
    for line in message.lines() {
        println!("cargo:warning={line}");
    }

    exit(1);
}
