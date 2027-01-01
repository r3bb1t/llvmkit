//! Two-field selector experiment. No methods or value constructors generated.
#![forbid(unsafe_code)]
use proc_macro::TokenStream;
use quote::{format_ident, quote};
use syn::{Data, DeriveInput, Fields, parse_macro_input};

#[proc_macro_derive(IrStruct)]
pub fn derive(input: TokenStream) -> TokenStream {
    let ast = parse_macro_input!(input as DeriveInput);
    let name = ast.ident;
    if let Data::Struct(body) = ast.data
        && let Fields::Named(fields) = body.fields
        && fields.named.len() == 2
    {
        let types = fields.named.iter().map(|x| &x.ty);
        let constants = fields.named.iter().enumerate().filter_map(|(i, f)| {
            let upper = format_ident!("{}", f.ident.as_ref()?.to_string().to_uppercase());
            Some(quote! {pub const #upper: ::surface::Field<Self,#i> = ::surface::Field::new();})
        });
        return quote! {
          impl ::surface::Record for #name {type Fields=(#(#types,)*);}
          impl ::surface::Type for #name {type Key=::surface::Struct<Self>;}
          impl #name {#(#constants)*}
        }
        .into();
    }
    quote!(compile_error!("experiment accepts two named fields");).into()
}
