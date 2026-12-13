//! Identified types affect module text, schema proofs and analysis results.
//! Structural interning of immutable types cannot authorize these writes.

use super::*;

/// A short reborrow of the authority to declare or define identified types.
/// The resulting handles borrow their module, independently of this loan.
#[derive(crate::Branded)]
#[branded(Debug)]
pub struct TypeWriter<'write, 'ctx, B: ModuleBrand> {
    module: &'ctx Module<B, Unverified>,
    authority: PublicationAuthority<'write, 'ctx>,
}

impl<'ctx, B: ModuleBrand + 'ctx> LayoutToken<'ctx, B> {
    /// Lend the authority to change identified types.
    pub fn types(&mut self) -> TypeWriter<'_, 'ctx, B> {
        TypeWriter {
            module: self.module(),
            authority: self.publication_authority(),
        }
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> crate::BodyOperands<'ctx, B> {
    /// The parser can introduce a fresh forward declaration inside a
    /// function. Changing an existing name or body needs the full layout.
    pub fn create_identified_struct(
        &mut self,
        name: &str,
    ) -> IrResult<StructType<'ctx, StructBodyDyn, B>> {
        TypeWriter {
            module: self.module(),
            authority: self.publication_authority(),
        }
        .create_identified_struct(name)
    }
}

impl<'ctx, B: ModuleBrand + 'ctx> TypeWriter<'_, 'ctx, B> {
    /// Mirror StructType::create. A collision uses the context's next
    /// available suffix. The name and type become visible together.
    pub fn create_identified_struct(
        &mut self,
        name: &str,
    ) -> IrResult<StructType<'ctx, StructBodyDyn, B>> {
        let owner = self.authority.core();
        let name = owner.context().available_struct_name(name, None)?;
        let edit = self.authority.begin_semantic_edit()?;
        let id = name.create(&edit);
        edit.complete();
        Ok(StructType::new(id, self.module.capability_ref()))
    }

    /// Create a distinct anonymous identified struct, as in StructType::create.
    pub fn anonymous_identified_struct(
        &mut self,
    ) -> Result<StructType<'ctx, StructBodyDyn, B>, crate::PublicationError> {
        let owner = self.authority.core();
        let edit = self.authority.begin_publication(None)?;
        let id = owner.context().create_anonymous_identified_struct(&edit);
        edit.complete();
        Ok(StructType::new(id, self.module.capability_ref()))
    }

    /// Get or create an identified struct. A hit makes no publication.
    pub fn get_or_insert_named_struct(
        &mut self,
        name: &str,
    ) -> Result<StructType<'ctx, StructBodyDyn, B>, crate::PublicationError> {
        let owner = self.authority.core();
        let id = match owner.context().named_struct(name) {
            Some(id) => {
                owner.require_uninterrupted()?;
                id
            }
            None => {
                let edit = self.authority.begin_publication(None)?;
                let id = owner.context().create_named_struct(&edit, name);
                edit.complete();
                id
            }
        };
        Ok(StructType::new(id, self.module.capability_ref()))
    }

    /// Obtain the declaration only if its body is still absent.
    pub fn opaque_struct(&mut self, name: &str) -> IrResult<StructType<'ctx, Opaque, B>> {
        let found = self.get_or_insert_named_struct(name)?;
        if !found.is_opaque() {
            return Err(IrError::StructBodyAlreadySet {
                name: name.to_owned(),
            });
        }
        Ok(found.retag::<Opaque>())
    }

    /// Idempotently intern the named LLVM struct type described by schema `S`,
    /// filling its body the first time from the field layouts.
    ///
    /// Only an unverified module can do this: it creates `%S` or sets the body
    /// of an opaque one, both of which change what the module prints, so a
    /// [`ModuleView`] or a verified module has no such method (D8). A body
    /// that differs is refused with [`IrError::StructBodyMismatch`] rather
    /// than rewritten. A struct this answers for keeps its name:
    /// [`set_struct_name`](Self::set_struct_name) refuses it.
    ///
    /// Mirrors `StructType::setBodyOrError` for the body: a hand-written
    /// schema that contains itself by value, directly or through others, is
    /// [`IrError::RecursiveStructBody`]. An empty `S::NAME` does not compile.
    ///
    /// Every refusal comes before anything is created, at any depth of the
    /// schema's fields, so a refused module is the module it was and a second
    /// call answers the same.
    pub fn get_or_insert_struct_of<S>(&mut self) -> IrResult<StructOf<'ctx, S, B>>
    where
        S: StructSchema,
    {
        self.module
            .capability_ref()
            .get_or_insert_struct_of::<S>(self.authority)
    }

    /// Set an identified struct's body through the erased handle.
    ///
    /// # Errors
    ///
    /// A struct or element type from another module is
    /// [`IrError::ForeignType`]; an element that cannot live in a struct —
    /// `void`, `label`, `metadata`, a function type or `token` — is
    /// [`IrError::InvalidTypeComponent`] (stricter than `StructType::setBody`,
    /// as [`struct_type`](Module::struct_type) explains); a literal struct is
    /// [`IrError::LiteralStructBodyNotSettable`]; a body already set is
    /// refused as `StructType::setBodyOrError` refuses it.
    pub fn set_struct_body_dyn<I, T>(
        &mut self,
        st: StructType<'ctx, StructBodyDyn, B, impl Capability>,
        elements: I,
        packed: bool,
    ) -> IrResult<()>
    where
        I: IntoIterator<Item = T>,
        T: IrType<'ctx, B>,
    {
        // Boundary: the caller's struct and element types, admitted against
        // this module before the struct is read or its body set.
        let owner = self.module.id();
        let st_id = st.slot_in(owner)?;
        let elems = struct_element_slots(owner, elements)?;
        let body = StructBody {
            elements: elems,
            packed,
        };
        let owner = self.authority.core();
        let body = owner.context().prepare_struct_body(st_id, body)?;
        let edit = self.authority.begin_semantic_edit()?;
        body.publish(&edit);
        edit.complete();
        Ok(())
    }

    /// Rename an identified struct, or remove its name with an empty `name`.
    /// Mirrors `StructType::setName`: a name already in use takes the first
    /// free `.N` suffix, as `%Foo.0`, and a struct with no name prints by
    /// number. A name read earlier through [`StructType::name`] stays valid.
    ///
    /// Stricter than `setName`, which renames anything: a struct a schema
    /// minted, or a whole check confirmed, keeps its name, because a [`StructOf`] or a
    /// [`SchemaValue`](crate::SchemaValue) proves the struct is `%S`, and the
    /// typed builds rest on that proof.
    ///
    /// # Errors
    ///
    /// A struct from another module is [`IrError::ForeignType`]; a literal
    /// struct is [`IrError::LiteralStructNameNotSettable`]; a struct a schema
    /// holds is [`IrError::SchemaStructNameNotSettable`].
    ///
    /// ```
    /// # use llvmkit_ir::Module;
    /// let mut module = Module::dynamic("doc")?;
    /// let mut key = module.layout_token();
    /// let mut m = key.types();
    /// let foo = m.get_or_insert_named_struct("Foo")?;
    /// let bar = m.get_or_insert_named_struct("Bar")?;
    /// m.set_struct_name(bar, "Foo")?;
    /// assert_eq!(foo.name(), Some("Foo"));
    /// assert_eq!(bar.name(), Some("Foo.0"));
    /// # Ok::<(), llvmkit_ir::IrError>(())
    /// ```
    pub fn set_struct_name<Body>(
        &mut self,
        st: StructType<'ctx, Body, B, impl Capability>,
        name: &str,
    ) -> IrResult<()>
    where
        Body: StructBodyState,
    {
        // Boundary: the caller's struct, admitted against this module before
        // it is read or renamed.
        let id = st.slot_in(self.module.id())?;
        let owner = self.authority.core();
        let Some(name) = owner.context().prepare_struct_name(id, name)? else {
            return owner.require_coherent();
        };
        let edit = self.authority.begin_semantic_edit()?;
        name.publish(&edit);
        edit.complete();
        Ok(())
    }

    /// Set an opaque identified struct's body, upgrading the handle to
    /// [`BodySet`].
    ///
    /// # Errors
    ///
    /// A struct or element type from another module is
    /// [`IrError::ForeignType`]; an element that cannot live in a struct —
    /// `void`, `label`, `metadata`, a function type or `token` — is
    /// [`IrError::InvalidTypeComponent`] (stricter than `StructType::setBody`,
    /// as [`struct_type`](Module::struct_type) explains); a body already set is
    /// refused as `StructType::setBodyOrError` refuses it.
    pub fn set_struct_body<I, T>(
        &mut self,
        opaque: StructType<'ctx, Opaque, B, impl Capability>,
        elements: I,
        packed: bool,
    ) -> IrResult<StructType<'ctx, BodySet, B>>
    where
        I: IntoIterator<Item = T>,
        T: IrType<'ctx, B>,
    {
        // Boundary: the caller's struct and element types, admitted against
        // this module before the body is set; the struct is re-minted at this
        // module's reference, so the body-set handle is `Mutable` whatever
        // capability the opaque one was given at.
        let owner = self.module.id();
        let opaque = opaque.admitted_at(self.module.capability_ref())?;
        // Internal: admitted on the line above.
        let opaque_id = opaque.slot_trusting_same_module();
        let elems = struct_element_slots(owner, elements)?;
        let body = StructBody {
            elements: elems,
            packed,
        };
        let owner = self.authority.core();
        let body = owner.context().prepare_struct_body(opaque_id, body)?;
        let edit = self.authority.begin_semantic_edit()?;
        body.publish(&edit);
        edit.complete();
        Ok(opaque.retag::<BodySet>())
    }

    /// Fixed-arity typed function type: `Ret (Params...)`.
    pub fn typed_function_type<Ret, Params>(&mut self) -> IrResult<FunctionType<'ctx, B>>
    where
        Ret: FunctionReturn,
        Params: FunctionParamList,
    {
        self.module
            .capability_ref()
            .typed_function_type::<Ret, Params>(self.authority, false, SignatureTarget::TypeOnly)
    }

    /// Fixed-arity typed function type from a Rust function-pointer
    /// schema (`fn(...) -> Ret`).
    pub fn typed_function_type_of<Sig>(&mut self) -> IrResult<FunctionType<'ctx, B>>
    where
        Sig: FunctionSignature,
    {
        self.typed_function_type::<Sig::Ret, Sig::Params>()
    }

    /// Variadic typed function type: `Ret (Params..., ...)`. `Params`
    /// describes only the fixed-prefix parameters — the trailing `...`
    /// is not itself a schema-typed parameter.
    pub fn typed_varargs_function_type<Ret, Params>(&mut self) -> IrResult<FunctionType<'ctx, B>>
    where
        Ret: FunctionReturn,
        Params: FunctionParamList,
    {
        self.module
            .capability_ref()
            .typed_function_type::<Ret, Params>(self.authority, true, SignatureTarget::TypeOnly)
    }

    /// Variadic typed function type from a Rust function-pointer schema.
    pub fn typed_varargs_function_type_of<Sig>(&mut self) -> IrResult<FunctionType<'ctx, B>>
    where
        Sig: FunctionSignature,
    {
        self.typed_varargs_function_type::<Sig::Ret, Sig::Params>()
    }
}
