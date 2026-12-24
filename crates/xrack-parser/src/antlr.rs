//! ANTLR Rust contexts mapped directly into the owned XRack syntax tree.
use crate::generated::{xracklexer::XrackLexer, xrackparser::*};
use antlr4rust::{
    InputStream, TokenSource,
    common_token_stream::CommonTokenStream,
    error_listener::ErrorListener,
    errors::ANTLRError,
    parser::Parser,
    parser_rule_context::ParserRuleContext,
    recognizer::Recognizer,
    tid::TidExt,
    token::Token,
    token_factory::TokenFactory,
    tree::{ParseTree, Tree},
};
use std::{cell::RefCell, rc::Rc};
use xrack_syntax::ast::*;

#[derive(Clone, Default)]
struct Errors(Rc<RefCell<Vec<Diagnostic>>>);

impl<'input, R: Recognizer<'input>> ErrorListener<'input, R> for Errors {
    fn syntax_error(
        &self,
        _: &R,
        _: Option<&<R::TF as TokenFactory<'input>>::Inner>,
        line: isize,
        column: isize,
        message: &str,
        _: Option<&ANTLRError>,
    ) {
        self.0.borrow_mut().push(Diagnostic {
            span: Span {
                line: line as usize,
                column: (column + 1) as usize,
                source: 0,
            },
            message: message.to_owned(),
        });
    }
}

pub fn parse(source: &str) -> Result<Document, Vec<Diagnostic>> {
    // A UTF-8 BOM does not count towards source columns.
    let tree = parse_tree(source.strip_prefix('\u{feff}').unwrap_or(source))?;
    let mut doc = document(&tree);
    let aliases = tree
        .typeAlias_all()
        .into_iter()
        .map(|alias| {
            (
                alias.identifier().required("type alias").get_text(),
                alias.typeName().required("alias target").get_text(),
                span(&*alias),
            )
        })
        .collect::<Vec<_>>();
    if !aliases.is_empty()
        || doc.records.iter().any(|r| r.name.contains('<'))
        || doc.components.iter().any(|c| c.name.contains('<'))
        || has_type_arguments(&tree)
    {
        xrack_syntax::specialize::expand(&mut doc, aliases, collection_library()?.clone())
            .map_err(|e| vec![e])?;
    }
    Ok(doc)
}

/// Shared parsed declarations for the compiler and editor.
pub fn collection_library() -> Result<&'static Document, Vec<Diagnostic>> {
    static LIBRARY: std::sync::OnceLock<Result<Document, Vec<Diagnostic>>> =
        std::sync::OnceLock::new();
    LIBRARY
        .get_or_init(|| parse_tree(include_str!("collections.xr")).map(|tree| document(&tree)))
        .as_ref()
        .map_err(Clone::clone)
}

fn parse_tree(source: &str) -> Result<Rc<DocumentContextAll<'_>>, Vec<Diagnostic>> {
    let errors = Errors::default();
    let mut lexer = XrackLexer::new(InputStream::new(source));
    lexer.remove_error_listeners();
    lexer.add_error_listener(Box::new(errors.clone()));
    let mut parser = XrackParser::new(CommonTokenStream::new(lexer));
    parser.remove_error_listeners();
    parser.add_error_listener(Box::new(errors.clone()));

    let tree = parser.document();
    let diagnostics = errors.0.take();
    if !diagnostics.is_empty() {
        return Err(diagnostics);
    }
    tree.map_err(|error| {
        vec![Diagnostic {
            span: Span {
                line: 1,
                column: 1,
                source: 0,
            },
            message: error.to_string(),
        }]
    })
}

/// Whitespace hints keyed by the original UTF-8 offset of each grammar token.
#[derive(Clone, Copy, Debug, Default)]
pub struct FormatToken {
    pub offset: usize,
    pub byte_len: usize,
    pub block: bool,
    pub attach_before: bool,
    pub attach_after: bool,
    pub joins_block: bool,
    pub space_before: bool,
}

/// Classify tokens whose spacing depends on their grammar context.
#[allow(non_upper_case_globals)] // ANTLR uses the grammar rule names for these constants.
pub fn format_tokens(source: &str) -> Result<Vec<FormatToken>, Vec<Diagnostic>> {
    let body = source.strip_prefix('\u{feff}').unwrap_or(source);
    let bom = source.len() - body.len();
    let tree = parse_tree(body)?;
    let mut result = Vec::new();
    let mut pending = vec![(tree as Rc<dyn XrackParserContext<'_>>, usize::MAX)];
    while let Some((node, parent)) = pending.pop() {
        let rule = node.get_rule_index();
        if let Some(leaf) =
            node.downcast_ref::<antlr4rust::tree::TerminalNode<'_, XrackParserContextType>>()
        {
            let token = &leaf.symbol;
            if token.get_token_type() == Xrack_EOF {
                continue;
            }
            let spelling = token.get_text();
            let block = match spelling {
                "{" | "}" => matches!(
                    parent,
                    RULE_component
                        | RULE_recordDecl
                        | RULE_slotFill
                        | RULE_enumDecl
                        | RULE_matchExpression
                        | RULE_viewMatch
                        | RULE_viewBlock
                        | RULE_functionDecl
                        | RULE_callbackImplementation
                        | RULE_element
                        | RULE_handler
                        | RULE_changeHandler
                        | RULE_matchStatement
                        | RULE_statementBlock
                        | RULE_ifExpression
                        | RULE_stateDecl
                        | RULE_stateTransition
                        | RULE_animationBody
                ),
                "[" | "]" => parent == RULE_stateBlock,
                _ => false,
            };
            let angle = matches!(
                parent,
                RULE_property | RULE_typeParameters | RULE_typeArguments
            ) && matches!(spelling, "<" | ">");
            let attach_before = spelling == "::"
                || (parent == RULE_oneWayBinding && spelling == "-")
                || (angle && spelling == ">")
                || (matches!(parent, RULE_typeParameters | RULE_typeArguments) && spelling == "<")
                || (spelling == "("
                    && matches!(
                        parent,
                        RULE_callback
                            | RULE_functionDecl
                            | RULE_callbackImplementation
                            | RULE_enumFieldTypes
                            | RULE_enumArguments
                            | RULE_enumPatternFields
                            | RULE_handler
                            | RULE_call
                            | RULE_imageUrl
                            | RULE_imageSlice
                            | RULE_markdown
                            | RULE_translation
                            | RULE_gradient
                    ))
                || (matches!(spelling, "px" | "%")
                    && matches!(parent, RULE_primary | RULE_gradientStop))
                || (spelling == "deg" && parent == RULE_gradientAngle)
                || (spelling == "[" && parent == RULE_iteration);
            let attach_after = spelling == "::"
                || (angle && spelling == "<")
                || (parent == RULE_recordBase && spelling == "..")
                || (matches!(spelling, "-" | "+" | "!")
                    && matches!(parent, RULE_unary | RULE_gradientAngle));
            result.push(FormatToken {
                offset: bom + token.get_start() as usize,
                byte_len: spelling.len(),
                block,
                attach_before,
                attach_after,
                joins_block: spelling == "else"
                    && matches!(parent, RULE_ifStatement | RULE_ifExpression | RULE_viewIf),
                space_before: spelling == ":" && parent == RULE_conditional,
            });
        } else {
            let children: Vec<_> = node.get_children().collect();
            pending.extend(children.into_iter().rev().map(|child| (child, rule)));
        }
    }
    Ok(result)
}

/// Compare the grammar token spellings after rewriting whitespace.
pub fn same_tokens(source: &str, expected: impl Iterator<Item = impl AsRef<str>>) -> bool {
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let errors = Errors::default();
    let mut lexer = XrackLexer::new(InputStream::new(source));
    lexer.remove_error_listeners();
    lexer.add_error_listener(Box::new(errors.clone()));
    for spelling in expected {
        let token = lexer.next_token();
        if token.get_token_type() == Xrack_EOF || token.get_text() != spelling.as_ref() {
            return false;
        }
    }
    lexer.next_token().get_token_type() == Xrack_EOF && errors.0.borrow().is_empty()
}

fn span<'input>(ctx: &impl ParserRuleContext<'input>) -> Span {
    let token = ctx.start();
    Span {
        line: token.get_line() as usize,
        column: (token.get_column() + 1) as usize,
        source: 0,
    }
}

fn type_span(ctx: &TypeNameContextAll<'_>) -> Span {
    // For a record list the type reference starts after the opening bracket.
    ctx.identifier().as_deref().map_or_else(|| span(ctx), span)
}

trait RequiredGrammarChild<T> {
    fn required(self, description: &str) -> T;
}

impl<T> RequiredGrammarChild<T> for Option<T> {
    #[expect(
        clippy::expect_used,
        reason = "AST conversion only receives error-free parse trees; the grammar requires these children"
    )]
    fn required(self, description: &str) -> T {
        self.expect(description)
    }
}

fn child_text<'input>(ctx: &impl ParserRuleContext<'input>, index: usize) -> String {
    ctx.get_child(index).required("grammar child").get_text()
}

fn starts_with<'input>(ctx: &impl ParserRuleContext<'input>, text: &str) -> bool {
    child_text(ctx, 0) == text
}

fn has_type_arguments(tree: &Rc<DocumentContextAll<'_>>) -> bool {
    let mut pending = vec![tree.clone() as Rc<dyn XrackParserContext<'_>>];
    while let Some(node) = pending.pop() {
        if node.get_rule_index() == RULE_typeArguments {
            return true;
        }
        pending.extend(node.get_children());
    }
    false
}

fn type_name<'input>(
    name: String,
    arguments: Option<Rc<TypeArgumentsContextAll<'input>>>,
) -> String {
    match arguments {
        Some(arguments) => name + &arguments.get_text(),
        None => name,
    }
}

fn template_name(name: String, params: Option<Rc<TypeParametersContextAll<'_>>>) -> String {
    match params {
        Some(params) => name + &params.get_text(),
        None => name,
    }
}

fn document(ctx: &DocumentContextAll<'_>) -> Document {
    Document {
        source_files: Vec::new(),
        imports: ctx
            .importDecl_all()
            .iter()
            .map(|import| Import {
                path: import.STRING().required("import path").get_text(),
                names: import
                    .importName_all()
                    .iter()
                    .map(|item| ImportName {
                        name: item.identifier(0).required("import name").get_text(),
                        alias: item.identifier(1).map(|id| id.get_text()),
                    })
                    .collect(),
                span: span(&**import),
            })
            .collect(),
        fonts: ctx
            .fontImport_all()
            .iter()
            .map(|font| FontImport {
                path: font.STRING().required("font path").get_text(),
                span: span(&**font),
                filename: None,
            })
            .collect(),
        translations: ctx
            .translationsDecl_all()
            .iter()
            .map(|declaration| TranslationImport {
                path: declaration
                    .STRING()
                    .required("translation catalog path")
                    .get_text(),
                span: span(&**declaration),
            })
            .collect(),
        records: ctx
            .recordDecl_all()
            .iter()
            .map(|record| RecordDef {
                declaration_name: None,
                name: template_name(
                    record.identifier().required("record name").get_text(),
                    record.typeParameters(),
                ),
                exported: starts_with(&**record, "export"),
                variants: Vec::new(),
                fields: record
                    .recordField_all()
                    .iter()
                    .map(|field| RecordField {
                        name: field.identifier().required("field name").get_text(),
                        ty: Type::from_source(&field.typeName().required("field type").get_text()),
                        type_span: type_span(&field.typeName().required("field type")),
                        span: span(&**field),
                    })
                    .collect(),
                span: span(&**record),
            })
            .chain(ctx.enumDecl_all().iter().map(|declaration| {
                let position = span(&**declaration);
                let name = template_name(
                    declaration.identifier().required("enum name").get_text(),
                    declaration.typeParameters(),
                );
                RecordDef {
                    declaration_name: None,
                    name,
                    exported: starts_with(&**declaration, "export"),
                    fields: vec![RecordField {
                        name: ENUM_TAG_FIELD.into(),
                        ty: Type::Int,
                        type_span: position,
                        span: position,
                    }],
                    variants: declaration
                        .enumVariant_all()
                        .iter()
                        .map(|variant| enum_variant(variant))
                        .collect(),
                    span: position,
                }
            }))
            .collect(),
        components: ctx
            .component_all()
            .iter()
            .map(|component| Component {
                name: template_name(
                    component
                        .identifier(0)
                        .required("component name")
                        .get_text(),
                    component.typeParameters(),
                ),
                global: component.identifier(1).is_none(),
                nonvisual: false,
                base: component.identifier(1).map_or_else(
                    || "Rectangle".into(),
                    |base| type_name(base.get_text(), component.typeArguments()),
                ),
                base_span: component
                    .identifier(1)
                    .map_or_else(|| span(&**component), |base| span(&*base)),
                exported: starts_with(&**component, "export"),
                members: members(component.member_all()),
                span: span(&**component),
                filename: None,
            })
            .collect(),
    }
}

fn enum_variant(ctx: &EnumVariantContextAll<'_>) -> EnumVariantDef {
    let name = ctx.identifier().required("variant name");
    let (shape, fields) = if let Some(payload) = ctx.enumFieldTypes() {
        if starts_with(&*payload, "(") {
            (
                EnumShape::Tuple,
                payload
                    .typeName_all()
                    .iter()
                    .enumerate()
                    .map(|(index, ty)| RecordField {
                        name: tuple_field(index),
                        ty: Type::from_source(&ty.get_text()),
                        type_span: type_span(ty),
                        span: span(&**ty),
                    })
                    .collect(),
            )
        } else {
            (
                EnumShape::Named,
                payload
                    .recordField_all()
                    .iter()
                    .map(|field| {
                        let ty = field.typeName().required("payload field type");
                        RecordField {
                            name: field.identifier().required("payload field").get_text(),
                            ty: Type::from_source(&ty.get_text()),
                            type_span: type_span(&ty),
                            span: span(&**field),
                        }
                    })
                    .collect(),
            )
        }
    } else {
        (EnumShape::Unit, Vec::new())
    };
    EnumVariantDef {
        name: name.get_text(),
        span: span(&*name),
        shape,
        fields,
    }
}

fn enum_pattern(ctx: &EnumPatternContextAll<'_>) -> EnumPattern {
    let name = ctx.identifier().required("pattern variant");
    let variant = EnumVariant {
        name: name.get_text(),
        span: span(&*name),
    };
    let (shape, fields) = if let Some(pattern) = ctx.enumPatternFields() {
        if starts_with(&*pattern, "(") {
            (
                EnumShape::Tuple,
                pattern
                    .identifier_all()
                    .iter()
                    .enumerate()
                    .map(|(index, binding)| EnumPatternField {
                        name: tuple_field(index),
                        span: span(&**binding),
                        binding: binding.get_text(),
                        binding_span: span(&**binding),
                    })
                    .collect(),
            )
        } else {
            (
                EnumShape::Named,
                pattern
                    .namedPatternField_all()
                    .iter()
                    .map(|field| {
                        let name = field.identifier(0).required("pattern field");
                        let binding = field.identifier(1).unwrap_or_else(|| name.clone());
                        EnumPatternField {
                            name: name.get_text(),
                            span: span(&*name),
                            binding: binding.get_text(),
                            binding_span: span(&*binding),
                        }
                    })
                    .collect(),
            )
        }
    } else {
        (EnumShape::Unit, Vec::new())
    };
    EnumPattern {
        variant,
        shape,
        fields,
    }
}

fn members(contexts: Vec<Rc<MemberContextAll<'_>>>) -> Vec<Member> {
    let mut result = Vec::new();
    for ctx in contexts {
        if let Some(animation) = ctx.animation() {
            let options = animation_options(&animation.animationBody().required("animation body"));
            result.extend(animation.identifier_all().into_iter().map(|target| {
                Member::Animation(Animation {
                    property: target.get_text(),
                    options: options.clone(),
                    span: span(&*animation),
                })
            }));
        } else if let Some(view) = ctx.view() {
            result.extend(view_elements(&view).into_iter().map(Member::Element));
        } else if let Some(function) = ctx.functionDecl() {
            result.extend(callback_with_body(
                function.identifier().required("function name").get_text(),
                function.namedParameter_all(),
                function.typeName().as_deref(),
                function.statement_all(),
                function.expression().as_deref(),
                &*function,
            ));
        } else if let Some(callback) = ctx.callbackImplementation() {
            result.extend(callback_with_body(
                callback.identifier().required("callback name").get_text(),
                callback.namedParameter_all(),
                callback.typeName().as_deref(),
                callback.statement_all(),
                callback.expression().as_deref(),
                &*callback,
            ));
        } else {
            result.push(member(&ctx));
        }
    }
    result
}

fn callback_with_body<'input>(
    name: String,
    named_parameters: Vec<Rc<NamedParameterContextAll<'_>>>,
    result_ty: Option<&TypeNameContextAll<'_>>,
    statements: Vec<Rc<StatementContextAll<'_>>>,
    result: Option<&ExpressionContextAll<'_>>,
    declaration: &impl ParserRuleContext<'input>,
) -> [Member; 2] {
    let position = span(declaration);
    let private = starts_with(declaration, "private");
    let public = starts_with(declaration, "public");
    let qualifier = child_text(declaration, usize::from(private || public));
    let pure = qualifier == "pure";
    let parameters: Vec<_> = named_parameters
        .iter()
        .map(|parameter| Parameter {
            name: parameter.identifier().required("parameter name").get_text(),
            ty: Type::from_source(&parameter.typeName().required("parameter type").get_text()),
        })
        .collect();
    let handler = Handler {
        signal_source: None,
        name: name.clone(),
        parameters: parameters
            .iter()
            .map(|parameter| parameter.name.clone())
            .collect(),
        parameter_spans: named_parameters
            .iter()
            .map(|parameter| span(&*parameter.identifier().required("parameter name")))
            .collect(),
        statements: statements.iter().map(|item| statement(item)).collect(),
        span: position,
        result: result.map(expression),
    };
    let callback = Callback {
        signal: false,
        method: private || public || qualifier == "function",
        observation: None,
        private,
        name,
        parameter_type_spans: named_parameters
            .iter()
            .map(|parameter| type_span(&parameter.typeName().required("parameter type")))
            .collect(),
        parameters,
        result_type_span: result_ty.map(type_span),
        span: position,
        return_type: result_ty.map(|ty| Type::from_source(&ty.get_text())),
        pure,
        alias: None,
        alias_span: None,
    };
    [Member::Callback(callback), Member::Handler(handler)]
}

fn animation_options(body: &AnimationBodyContextAll<'_>) -> Vec<AnimationOption> {
    body.animationField_all()
        .into_iter()
        .map(|field| {
            let value = if let Some(value) = field.NUMBER() {
                AnimationValue::Milliseconds(value.get_text())
            } else {
                AnimationValue::Expression(expression(
                    &field.expression().required("animation option"),
                ))
            };
            AnimationOption {
                name: field
                    .identifier()
                    .map_or_else(|| "duration".into(), |name| name.get_text()),
                value,
                span: span(&*field),
            }
        })
        .collect()
}

fn state_block(block: &StateBlockContextAll<'_>) -> StateBlock {
    let states = block
        .stateDecl_all()
        .into_iter()
        .map(|state| {
            let changes = state
                .stateBinding_all()
                .into_iter()
                .map(|binding| Binding {
                    name: binding.reference().required("state target").get_text(),
                    value: expression(&binding.expression().required("state binding")),
                    span: span(&*binding),
                    initial: false,
                    two_way: false,
                })
                .collect();
            let transitions = state
                .stateTransition_all()
                .into_iter()
                .map(|transition| {
                    let animations = transition
                        .transitionAnimation_all()
                        .into_iter()
                        .flat_map(|animation| {
                            let options = animation_options(
                                &animation
                                    .animationBody()
                                    .required("transition animation body"),
                            );
                            let span = span(&*animation);
                            let mut targets: Vec<_> = animation
                                .reference_all()
                                .into_iter()
                                .map(|target| target.get_text())
                                .collect();
                            if targets.is_empty() {
                                targets.push("*".into());
                            }
                            targets.into_iter().map(move |property| Animation {
                                property,
                                options: options.clone(),
                                span,
                            })
                        })
                        .collect();
                    StateTransition {
                        direction: child_text(&*transition, 0),
                        animations,
                    }
                })
                .collect();
            State {
                name: state.identifier().required("state name").get_text(),
                when: state.expression().as_deref().map(expression),
                changes,
                transitions,
                span: span(&*state),
            }
        })
        .collect();
    StateBlock {
        states,
        span: span(block),
    }
}

fn member(ctx: &MemberContextAll<'_>) -> Member {
    if let Some(property) = ctx.property() {
        let alias = property.reference();
        let value = property.expression().as_deref().map(expression);
        let mode = if value.is_some() {
            if child_text(&*property, property.get_child_count() - 3) == ":" {
                PropertyMode::Once
            } else {
                PropertyMode::Formula
            }
        } else {
            PropertyMode::Stored
        };
        let value = value.or_else(|| alias.as_deref().map(reference_expr));
        Member::Property(Property {
            mode,
            name: property.identifier().required("property name").get_text(),
            ty: Type::from_source(&property.typeName().required("property type").get_text()),
            type_span: type_span(&property.typeName().required("property type")),
            visibility: property
                .visibility()
                .map_or_else(|| "private".into(), |v| v.get_text()),
            value,
            two_way: alias.is_some(),
            span: span(&*property),
        })
    } else if let Some(callback) = ctx.callback() {
        Member::Callback(Callback {
            signal: starts_with(&*callback, "signal"),
            method: false,
            observation: None,
            private: false,
            name: callback.identifier().required("callback name").get_text(),
            parameters: callback
                .parameter_all()
                .iter()
                .map(|parameter| Parameter {
                    name: parameter
                        .identifier()
                        .map_or_else(String::new, |id| id.get_text()),
                    ty: Type::from_source(
                        &parameter.typeName().required("parameter type").get_text(),
                    ),
                })
                .collect(),
            parameter_type_spans: callback
                .parameter_all()
                .iter()
                .map(|param| type_span(&param.typeName().required("parameter type")))
                .collect(),
            result_type_span: callback.typeName().as_deref().map(type_span),
            span: span(&*callback),
            return_type: callback
                .typeName()
                .map(|ty| Type::from_source(&ty.get_text())),
            pure: starts_with(&*callback, "pure"),
            alias: callback.reference().map(|reference| reference.get_text()),
            alias_span: callback.reference().as_deref().map(span),
        })
    } else if let Some(binding) = ctx.binding() {
        let reference = binding.reference();
        let value = match &reference {
            Some(reference) => reference_expr(reference),
            None => expression(&binding.expression().required("binding expression")),
        };
        Member::Binding(Binding {
            name: binding.identifier().required("binding name").get_text(),
            value,
            span: span(&*binding),
            initial: child_text(&*binding, 1) == ":",
            two_way: reference.is_some(),
        })
    } else if let Some(change) = ctx.changeHandler() {
        let names = change.identifier_all();
        Member::Handler(Handler {
            signal_source: None,
            name: format!("@changed.{}", names[0].get_text()),
            parameters: names[1..].iter().map(|name| name.get_text()).collect(),
            parameter_spans: names[1..].iter().map(|name| span(&**name)).collect(),
            statements: change
                .statement_all()
                .iter()
                .map(|stmt| statement(stmt))
                .collect(),
            span: span(&*change),
            result: None,
        })
    } else if let Some(handler) = ctx.handler() {
        Member::Handler(Handler {
            signal_source: handler.signalSource().map(|source| source.get_text()),
            name: handler.identifier(0).required("handler name").get_text(),
            parameters: handler
                .identifier_all()
                .into_iter()
                .skip(1)
                .map(|id| id.get_text())
                .collect(),
            parameter_spans: handler
                .identifier_all()
                .iter()
                .skip(1)
                .map(|id| span(&**id))
                .collect(),
            statements: handler
                .statement_all()
                .iter()
                .map(|ctx| statement(ctx))
                .collect(),
            span: handler
                .signalSource()
                .as_deref()
                .map_or_else(|| span(&*handler), span),
            result: handler.expression().as_deref().map(expression),
        })
    } else if let Some(block) = ctx.stateBlock() {
        Member::States(state_block(&block))
    } else if let Some(marker) = ctx.slotMarker() {
        let mut names = marker.identifier_all().into_iter();
        let name = names.next().required("slot name").get_text();
        Member::SlotMarker {
            name,
            arguments: names.map(|name| name.get_text()).collect(),
            span: span(&*marker),
        }
    } else if let Some(fill) = ctx.slotFill() {
        let mut names = fill.identifier_all().into_iter();
        let name = names.next().required("slot name").get_text();
        Member::SlotFill {
            name,
            parameters: names.map(|name| (name.get_text(), span(&*name))).collect(),
            members: members(fill.member_all()),
            span: span(&*fill),
        }
    } else if starts_with(ctx, "@children") {
        Member::Children(span(ctx))
    } else {
        unreachable!("non-animation member alternative")
    }
}

// Normalize view blocks to existing guarded elements and repeat templates.
fn view_elements(ctx: &ViewContextAll<'_>) -> Vec<Element> {
    if let Some(child) = ctx.element() {
        vec![element(&child)]
    } else if let Some(branch) = ctx.viewIf() {
        view_if(&branch)
    } else if let Some(loop_view) = ctx.viewFor() {
        let mut children = view_block(&loop_view.viewBlock().required("repeat view block"));
        let position = span(&*loop_view);
        let mut template = match children.as_mut_slice() {
            [only] if only.condition.is_none() && only.repeat.is_none() => {
                children.pop().required("repeat template")
            }
            _ => view_group(children, position),
        };
        template.repeat = Some(iteration(
            &loop_view.iteration().required("repeat iteration"),
        ));
        vec![template]
    } else {
        view_match(&ctx.viewMatch().required("view match"))
    }
}

fn view_block(ctx: &ViewBlockContextAll<'_>) -> Vec<Element> {
    ctx.view_all()
        .iter()
        .flat_map(|child| view_elements(child))
        .collect()
}

fn view_group(children: Vec<Element>, position: Span) -> Element {
    Element {
        placement_scope: None,
        view_match: None,
        id: None,
        ty: "VerticalLayout".into(),
        type_span: position,
        members: children.into_iter().map(Member::Element).collect(),
        span: position,
        condition: None,
        repeat: None,
    }
}

fn view_if(ctx: &ViewIfContextAll<'_>) -> Vec<Element> {
    let condition = expression(&ctx.expression().required("view condition"));
    let position = span(ctx);
    let mut then_children = view_block(&ctx.viewBlock(0).required("then view block"));
    if then_children.is_empty() {
        // Keep a guard to type-check the condition even when the branch has no views.
        let mut empty = view_group(Vec::new(), position);
        empty.members.push(Member::Binding(Binding {
            name: "visible".into(),
            value: Expr {
                kind: ExprKind::Literal {
                    value: "false".into(),
                    ty: Type::Bool,
                },
                span: position,
            },
            span: position,
            initial: true,
            two_way: false,
        }));
        then_children.push(empty);
    }
    let else_children = if let Some(nested) = ctx.viewIf() {
        view_if(&nested)
    } else {
        ctx.viewBlock(1)
            .as_deref()
            .map_or_else(Vec::new, view_block)
    };
    let negative = Expr {
        span: condition.span,
        kind: ExprKind::Unary {
            op: "!".into(),
            value: Box::new(condition.clone()),
        },
    };
    guard_views(then_children, &condition)
        .chain(guard_views(else_children, &negative))
        .collect()
}

fn guard_views(children: Vec<Element>, guard: &Expr) -> impl Iterator<Item = Element> {
    children.into_iter().map(|mut child| {
        if child.repeat.is_some() {
            // Do not evaluate a repeat's model or materialize rows for an inactive branch.
            let position = child.span;
            child = view_group(vec![child], position);
        }
        child.condition = Some(match child.condition.take() {
            Some(condition) => Expr {
                kind: ExprKind::Binary {
                    op: "&&".into(),
                    left: Box::new(guard.clone()),
                    right: Box::new(condition),
                },
                span: guard.span,
            },
            None => guard.clone(),
        });
        child
    })
}

fn view_match(branch: &ViewMatchContextAll<'_>) -> Vec<Element> {
    let mut result = Vec::new();
    let position = span(branch);
    let selector = expression(&branch.expression().required("view match scrutinee"));
    let arms = branch.viewArm_all();
    let patterns: Vec<_> = arms
        .iter()
        .map(|arm| enum_pattern(&arm.enumPattern().required("view match pattern")))
        .collect();
    for (selected, arm) in arms.into_iter().enumerate() {
        let mut child = element(&arm.element().required("view match element"));
        child.view_match = Some(ViewMatch {
            selector: Box::new(selector.clone()),
            pattern: patterns[selected].clone(),
            guard: child.condition.take(),
        });
        let condition = Expr {
            kind: ExprKind::Match {
                selector: Box::new(selector.clone()),
                arms: patterns
                    .iter()
                    .cloned()
                    .enumerate()
                    .map(|(index, mut pattern)| {
                        for field in &mut pattern.fields {
                            field.binding = "_".into();
                        }
                        MatchArm {
                            result: Expr {
                                kind: ExprKind::Literal {
                                    value: (index == selected).to_string(),
                                    ty: Type::Bool,
                                },
                                span: pattern.variant.span,
                            },
                            pattern,
                        }
                    })
                    .collect(),
            },
            span: position,
        };
        child.condition = Some(condition);
        result.push(child);
    }
    result
}

fn element(element: &ElementContextAll<'_>) -> Element {
    let first = element
        .identifier(0)
        .required("element kind or id")
        .get_text();
    let (id, ty) = match element.identifier(1) {
        Some(kind) => (Some(first), kind.get_text()),
        None => (None, first),
    };
    Element {
        placement_scope: None,
        view_match: None,
        type_span: span(
            &*element
                .identifier(usize::from(id.is_some()))
                .required("element type"),
        ),
        id,
        ty: type_name(ty, element.typeArguments()),
        members: members(element.member_all()),
        span: span(element),
        condition: element
            .conditionClause()
            .map(|condition| expression(&condition.expression().required("condition expression"))),
        repeat: element
            .repeatClause()
            .map(|repeat| iteration(&repeat.iteration().required("repeat iteration"))),
    }
}

fn statement(ctx: &StatementContextAll<'_>) -> Statement {
    if let Some(branch) = ctx.matchStatement() {
        Statement::Match {
            selector: expression(&branch.expression().required("match scrutinee")),
            arms: branch
                .statementArm_all()
                .iter()
                .map(|arm| {
                    (
                        enum_pattern(&arm.enumPattern().required("match pattern")),
                        statement_block(&arm.statementBlock().required("match arm body")),
                    )
                })
                .collect(),
            span: span(&*branch),
        }
    } else if let Some(branch) = ctx.ifStatement() {
        if_statement(&branch)
    } else if let Some(loop_stmt) = ctx.forStatement() {
        Statement::For {
            iteration: iteration(&loop_stmt.iteration().required("loop iteration")),
            body: statement_block(&loop_stmt.statementBlock().required("loop body")),
            span: span(&*loop_stmt),
        }
    } else if let Some(jump) = ctx.jumpStatement() {
        Statement::Jump {
            jump: if starts_with(&*jump, "return") {
                Jump::Return
            } else if starts_with(&*jump, "break") {
                Jump::Break
            } else {
                Jump::Continue
            },
            value: jump.expression().as_deref().map(expression),
            span: span(&*jump),
        }
    } else if let Some(local) = ctx.letStatement() {
        let name = local.identifier().required("local binding name");
        Statement::Let {
            mutable: local.mutableMarker().is_some(),
            local: name.get_text(),
            ty: local.typeName().map(|ty| Type::from_source(&ty.get_text())),
            type_span: local.typeName().as_deref().map(type_span),
            value: expression(&local.expression().required("local initializer")),
            span: span(&*local),
            name_span: span(&*name),
        }
    } else if let Some(invocation) = ctx.call() {
        Statement::Call(call(&invocation))
    } else {
        Statement::Assignment(Assignment {
            target: ctx.reference().required("assignment target").get_text(),
            op: ctx
                .assignmentOp()
                .required("assignment operator")
                .get_text(),
            value: expression(&ctx.expression().required("assignment value")),
            span: span(ctx),
        })
    }
}

fn if_statement(ctx: &IfStatementContextAll<'_>) -> Statement {
    Statement::If {
        condition: expression(&ctx.expression().required("if condition")),
        then_body: statement_block(&ctx.statementBlock(0).required("if body")),
        else_body: if let Some(branch) = ctx.ifStatement() {
            vec![if_statement(&branch)]
        } else {
            ctx.statementBlock(1)
                .as_deref()
                .map_or_else(Vec::new, statement_block)
        },
        span: span(ctx),
    }
}

fn statement_block(ctx: &StatementBlockContextAll<'_>) -> Vec<Statement> {
    ctx.statement_all()
        .iter()
        .map(|ctx| statement(ctx))
        .collect()
}

fn iteration(ctx: &IterationContextAll<'_>) -> Repeat {
    let item = ctx.identifier(0).required("iteration item");
    let index = ctx.identifier(1);
    Repeat {
        item: item.get_text(),
        index: index.as_ref().map(|id| id.get_text()),
        model: expression(&ctx.expression().required("iteration source")),
        item_span: span(&*item),
        index_span: index.as_deref().map_or_else(Span::default, span),
    }
}

fn call(ctx: &CallContextAll<'_>) -> Call {
    Call {
        callee: ctx.reference().required("callee").get_text(),
        arguments: ctx
            .expression_all()
            .iter()
            .map(|arg| expression(arg))
            .collect(),
        span: span(ctx),
    }
}

fn reference_expr(ctx: &ReferenceContextAll<'_>) -> Expr {
    Expr {
        kind: ExprKind::Reference(ctx.get_text()),
        span: span(ctx),
    }
}

fn expression(ctx: &ExpressionContextAll<'_>) -> Expr {
    if let Some(lambda) = ctx.lambdaExpression() {
        let binding = lambda.identifier().required("lambda parameter");
        return Expr {
            span: span(ctx),
            kind: ExprKind::Lambda {
                parameter: binding.get_text(),
                body: Box::new(expression(&lambda.expression().required("lambda body"))),
            },
        };
    }
    let ctx = ctx.conditional().required("conditional expression");
    let condition = logical_or(&ctx.logicalOr().required("logical expression"));
    let Some(yes) = ctx.expression(0) else {
        return condition;
    };
    let no = ctx.expression(1).required("conditional alternative");
    Expr {
        kind: ExprKind::Conditional {
            condition: Box::new(condition),
            yes: Box::new(expression(&yes)),
            no: Box::new(expression(&no)),
        },
        span: span(&*ctx),
    }
}

fn binary_chain<'input>(
    ctx: &impl ParserRuleContext<'input>,
    mut operands: impl Iterator<Item = Expr>,
) -> Expr {
    let first = operands.next().required("left operand");
    operands.enumerate().fold(first, |left, (i, right)| Expr {
        kind: ExprKind::Binary {
            op: child_text(ctx, 2 * i + 1),
            left: Box::new(left),
            right: Box::new(right),
        },
        span: span(ctx),
    })
}

fn logical_or(ctx: &LogicalOrContextAll<'_>) -> Expr {
    binary_chain(
        ctx,
        ctx.logicalAnd_all().iter().map(|child| logical_and(child)),
    )
}
fn logical_and(ctx: &LogicalAndContextAll<'_>) -> Expr {
    binary_chain(ctx, ctx.equality_all().iter().map(|child| equality(child)))
}
fn equality(ctx: &EqualityContextAll<'_>) -> Expr {
    binary_chain(
        ctx,
        ctx.comparison_all().iter().map(|child| comparison(child)),
    )
}
fn comparison(ctx: &ComparisonContextAll<'_>) -> Expr {
    binary_chain(ctx, ctx.additive_all().iter().map(|child| additive(child)))
}
fn additive(ctx: &AdditiveContextAll<'_>) -> Expr {
    binary_chain(
        ctx,
        ctx.multiplicative_all()
            .iter()
            .map(|child| multiplicative(child)),
    )
}
fn multiplicative(ctx: &MultiplicativeContextAll<'_>) -> Expr {
    binary_chain(ctx, ctx.unary_all().iter().map(|child| unary(child)))
}

fn unary(ctx: &UnaryContextAll<'_>) -> Expr {
    if let Some(primary) = ctx.primary() {
        return primary_expr(&primary);
    }
    Expr {
        kind: ExprKind::Unary {
            op: child_text(ctx, 0),
            value: Box::new(unary(&ctx.unary().required("unary operand"))),
        },
        span: span(ctx),
    }
}

fn if_expression(ctx: &IfExpressionContextAll<'_>) -> Expr {
    let condition = expression(&ctx.expression(0).required("if condition"));
    let yes = expression(&ctx.expression(1).required("if branch value"));
    let no = match ctx.ifExpression() {
        Some(nested) => if_expression(&nested),
        None => expression(&ctx.expression(2).required("else branch value")),
    };
    Expr {
        kind: ExprKind::Conditional {
            condition: Box::new(condition),
            yes: Box::new(yes),
            no: Box::new(no),
        },
        span: span(ctx),
    }
}

fn primary_expr(ctx: &PrimaryContextAll<'_>) -> Expr {
    if let Some(inner) = ctx.expression() {
        return expression(&inner);
    }
    if let Some(reference) = ctx.reference() {
        return reference_expr(&reference);
    }
    if let Some(gradient) = ctx.gradient() {
        return gradient_expr(&gradient);
    }
    if let Some(branch) = ctx.ifExpression() {
        return if_expression(&branch);
    }
    let kind = if let Some(value) = ctx.enumValue() {
        let variant = value.identifier(1).required("enum variant");
        let (shape, fields) = if let Some(arguments) = value.enumArguments() {
            if starts_with(&*arguments, "(") {
                (
                    EnumShape::Tuple,
                    arguments
                        .expression_all()
                        .iter()
                        .enumerate()
                        .map(|(index, value)| RecordValue {
                            name: tuple_field(index),
                            span: span(&**value),
                            value: expression(value),
                        })
                        .collect(),
                )
            } else {
                (
                    EnumShape::Named,
                    arguments
                        .recordValue_all()
                        .iter()
                        .map(|field| RecordValue {
                            name: field.identifier().required("payload field").get_text(),
                            span: span(&**field),
                            value: expression(&field.expression().required("payload value")),
                        })
                        .collect(),
                )
            }
        } else {
            (EnumShape::Unit, Vec::new())
        };
        ExprKind::EnumValue {
            name: type_name(
                value.identifier(0).required("enum type").get_text(),
                value.typeArguments(),
            ),
            variant: EnumVariant {
                name: variant.get_text(),
                span: span(&*variant),
            },
            shape,
            fields,
        }
    } else if let Some(branch) = ctx.matchExpression() {
        ExprKind::Match {
            selector: Box::new(expression(&branch.expression().required("match scrutinee"))),
            arms: branch
                .matchArm_all()
                .iter()
                .map(|arm| MatchArm {
                    pattern: enum_pattern(&arm.enumPattern().required("match pattern")),
                    result: expression(&arm.expression().required("match result")),
                })
                .collect(),
        }
    } else if let Some(invocation) = ctx.call() {
        ExprKind::Call(call(&invocation))
    } else if let Some(url) = ctx.imageUrl() {
        let path = url.STRING().required("image URL").get_text();
        if let Some(slice) = url.imageSlice() {
            ExprKind::SlicedImageUrl {
                path,
                slice: slice.IDENT().required("image modifier").get_text(),
                edges: slice
                    .imageEdge_all()
                    .iter()
                    .map(|edge| edge.get_text())
                    .collect(),
            }
        } else {
            ExprKind::ImageUrl(path)
        }
    } else if let Some(url) = ctx.meshUrl() {
        let path = url.STRING().required("mesh URL").get_text();
        let options: Vec<_> = url
            .identifier_all()
            .iter()
            .map(|mode| mode.get_text())
            .collect();
        if options.is_empty() {
            ExprKind::MeshUrl(path)
        } else {
            ExprKind::MeshUrlWithOptions { path, options }
        }
    } else if let Some(url) = ctx.environmentUrl() {
        ExprKind::EnvironmentUrl(url.STRING().required("environment URL").get_text())
    } else if let Some(url) = ctx.textureUrl() {
        ExprKind::TextureUrl {
            path: url.STRING().required("3D texture URL").get_text(),
            options: url
                .identifier_all()
                .iter()
                .map(|option| option.get_text())
                .collect(),
        }
    } else if let Some(url) = ctx.shaderUrl() {
        ExprKind::ShaderUrl(url.STRING().required("shader URL").get_text())
    } else if let Some(url) = ctx.materialShaderUrl() {
        ExprKind::MaterialShaderUrl(url.STRING().required("material shader URL").get_text())
    } else if let Some(url) = ctx.skyShaderUrl() {
        ExprKind::SkyShaderUrl(url.STRING().required("sky shader URL").get_text())
    } else if let Some(url) = ctx.instanceTableUrl() {
        ExprKind::InstanceTableUrl(url.STRING().required("instance table URL").get_text())
    } else if let Some(url) = ctx.particleShapeUrl() {
        ExprKind::ParticleShapeUrl(url.STRING().required("particle shape URL").get_text())
    } else if let Some(file) = ctx.textFile() {
        ExprKind::TextFile(file.STRING().required("text file path").get_text())
    } else if let Some(markdown) = ctx.markdown() {
        ExprKind::Markdown(markdown.STRING().required("Markdown string").get_text())
    } else if let Some(translation) = ctx.translation() {
        ExprKind::Translation {
            id: translation.STRING().required("translation ID").get_text(),
            arguments: translation
                .recordValue_all()
                .iter()
                .map(|argument| RecordValue {
                    span: span(&**argument),
                    name: argument.identifier().required("argument name").get_text(),
                    value: expression(&argument.expression().required("argument value")),
                })
                .collect(),
        }
    } else if let Some(array) = ctx.arrayLiteral() {
        ExprKind::Array(
            array
                .expression_all()
                .iter()
                .map(|item| expression(item))
                .collect(),
        )
    } else if let Some(record) = ctx.recordLiteral() {
        ExprKind::Record {
            name: type_name(
                record.identifier().required("record type").get_text(),
                record.typeArguments(),
            ),
            fields: record
                .recordValue_all()
                .iter()
                .map(|value| RecordValue {
                    span: span(&**value),
                    name: value.identifier().required("record field").get_text(),
                    value: expression(&value.expression().required("record field value")),
                })
                .collect(),
            base: record
                .recordBase()
                .map(|base| Box::new(expression(&base.expression().required("record base")))),
        }
    } else {
        let value = child_text(ctx, 0);
        let ty = if ctx.STRING().is_some() {
            Type::String
        } else if ctx.COLOR().is_some() {
            Type::Color
        } else if ctx.UNIT().is_some() {
            Type::Length
        } else if ctx.get_child(1).is_some() {
            Type::Percent
        } else if ctx.NUMBER().is_none() {
            Type::Bool
        } else if value.contains(['.', 'e', 'E']) {
            Type::Float
        } else {
            Type::Int
        };
        ExprKind::Literal { value, ty }
    };
    Expr {
        kind,
        span: span(ctx),
    }
}

fn gradient_expr(ctx: &GradientContextAll<'_>) -> Expr {
    let stops = ctx
        .gradientStop_all()
        .iter()
        .map(|stop| GradientStop {
            color: expression(&stop.expression().required("gradient color")),
            position: stop.NUMBER().map(|position| position.get_text()),
            span: span(&**stop),
        })
        .collect();
    let kind = match ctx.gradientAngle() {
        Some(angle) => ExprKind::LinearGradient {
            angle: angle
                .get_text()
                .strip_suffix("deg")
                .required("degree suffix")
                .into(),
            stops,
        },
        None => ExprKind::RadialGradient { stops },
    };
    Expr {
        kind,
        span: span(ctx),
    }
}
