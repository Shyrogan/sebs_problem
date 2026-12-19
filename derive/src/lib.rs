use heck::ToKebabCase;
use proc_macro::TokenStream;
use quote::quote;
use syn::{
    Data, DeriveInput, Error, Expr, Fields, Lit, LitStr, Result, Variant, ext::IdentExt,
    parse_macro_input,
};

/// Derive RFC 9457 metadata from enum variants with #[response(status = ...)].
#[proc_macro_derive(Problem, attributes(response, problem))]
pub fn derive(input: TokenStream) -> TokenStream {
    expand(parse_macro_input!(input as DeriveInput))
        .unwrap_or_else(Error::into_compile_error)
        .into()
}

fn expand(input: DeriveInput) -> Result<proc_macro2::TokenStream> {
    let name = input.ident;
    let Data::Enum(data) = input.data else {
        return Err(Error::new_spanned(name, "Problem requires an enum"));
    };
    let package = std::env::var("CARGO_PKG_NAME")
        .map_err(|_| Error::new_spanned(&name, "missing CARGO_PKG_NAME"))?;
    let prefix = format!(
        "urn:{}:{}",
        package.to_kebab_case(),
        name.unraw().to_string().to_kebab_case()
    );
    let mut internal = None;
    let mut definitions = Vec::new();
    let mut arms = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (index, variant) in data.variants.iter().enumerate() {
        let ident = &variant.ident;
        let mut type_uri = None;
        let fields = match variant.fields {
            Fields::Unit => quote!(),
            Fields::Unnamed(_) => quote!((..)),
            Fields::Named(_) => quote!({ .. }),
        };
        let (status, title) = metadata(variant)?;
        let mut fallback = false;
        for attr in variant
            .attrs
            .iter()
            .filter(|a| a.path().is_ident("problem"))
        {
            attr.parse_nested_meta(|meta| {
                if meta.path.is_ident("type_uri") {
                    if type_uri.is_some() {
                        return Err(meta.error("duplicate type_uri"));
                    }
                    let literal: LitStr = meta.value()?.parse()?;
                    let uri = literal.value();
                    if uri.is_empty() || uri.contains(char::is_whitespace) {
                        return Err(Error::new_spanned(
                            literal,
                            "expected a non-empty URI without whitespace",
                        ));
                    }
                    type_uri = Some(uri);
                    return Ok(());
                }
                if !meta.path.is_ident("internal") {
                    return Err(meta.error("expected internal or type_uri"));
                }
                if internal.is_some() {
                    return Err(meta.error("only one #[problem(internal)] is allowed"));
                }
                if !matches!(variant.fields, Fields::Unit) {
                    return Err(meta.error("#[problem(internal)] requires a unit variant"));
                }
                internal = Some(ident);
                fallback = true;
                Ok(())
            })?;
        }
        let uri = type_uri
            .unwrap_or_else(|| format!("{prefix}:{}", ident.unraw().to_string().to_kebab_case()));
        if !seen.insert(uri.clone()) {
            return Err(Error::new_spanned(ident, "duplicate problem URI"));
        }
        let status = if fallback {
            quote!({
                let code = #status;
                assert!(code.as_u16() >= 500, "#[problem(internal)] requires a 5xx status");
                code
            })
        } else {
            status
        };
        definitions.push(quote! {
            ::sebs_problem::Definition { status: #status, type_uri: #uri, title: #title }
        });
        arms.push(quote!(Self::#ident #fields => Self::DEFINITIONS[#index]));
    }

    let (impl_generics, ty_generics, bounds) = input.generics.split_for_impl();
    let fallback = internal.map(|ident| {
        quote! {
            impl #impl_generics ::sebs_problem::InternalProblem for #name #ty_generics #bounds {
                fn internal() -> Self { Self::#ident }
            }
        }
    });
    Ok(quote! {
        #fallback
        impl #impl_generics ::sebs_problem::ProblemType for #name #ty_generics #bounds {
            const DEFINITIONS: &'static [::sebs_problem::Definition] = &[#(#definitions),*];
            fn definition(&self) -> ::sebs_problem::Definition {
                match self { #(#arms),* }
            }
        }
    })
}

fn metadata(variant: &Variant) -> Result<(proc_macro2::TokenStream, proc_macro2::TokenStream)> {
    let mut status = None;
    let mut description = None;
    let mut message = None;
    for attr in &variant.attrs {
        if attr.path().is_ident("error") {
            // Never evaluate Display or interpolate potentially sensitive fields.
            if let Ok(text) = attr.parse_args::<LitStr>()
                && !text.value().contains(['{', '}'])
            {
                message = Some(text);
            }
        } else if attr.path().is_ident("response") {
            attr.parse_nested_meta(|meta| {
                if meta.path.is_ident("status") {
                    if status.is_some() {
                        return Err(meta.error("duplicate status"));
                    }
                    let value: Expr = meta.value()?.parse()?;
                    status = Some(match &value {
                        Expr::Path(path) => {
                            let code = &path.path.segments.last().unwrap().ident;
                            quote!(::sebs_problem::StatusCode::#code)
                        }
                        Expr::Lit(literal) if matches!(literal.lit, Lit::Int(_)) => {
                            quote!(match ::sebs_problem::StatusCode::from_u16(#value) {
                                Ok(code) => code, Err(_) => panic!("invalid HTTP status"),
                            })
                        }
                        _ => {
                            return Err(Error::new_spanned(
                                value,
                                "expected HTTP status name or integer",
                            ));
                        }
                    });
                } else if meta.path.is_ident("description") {
                    if description.is_some() {
                        return Err(meta.error("duplicate description"));
                    }
                    description = Some(meta.value()?.parse::<LitStr>()?);
                } else {
                    return Err(meta.error("expected status or description"));
                }
                Ok(())
            })?;
        }
    }
    let status = status
        .ok_or_else(|| Error::new_spanned(&variant.ident, "missing #[response(status = ...)]"))?;
    let title = match description.or(message) {
        Some(text) => quote!(Some(#text)),
        None => quote!(None),
    };
    Ok((
        quote!({
            let code = #status;
            assert!(code.as_u16() >= 400 && code.as_u16() < 600, "expected a 4xx or 5xx status");
            code
        }),
        title,
    ))
}
