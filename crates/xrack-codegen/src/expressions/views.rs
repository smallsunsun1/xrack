//! Generate Rust expressions for views.

use crate::{
    ExpressionContext, Generator, ItemKind, OperationKind, OperationRef, TableRead, TokenStream,
    format_ident, from_host, list_key_index_method, list_selection_info_method,
    list_selection_keys_method, owner, parameter_ident, quote, table_history_item,
    table_history_method, table_selection_field, table_selection_snapshot_method, table_sort_field,
    tree_selection_info_method, tree_selection_keys_method, tree_snapshot_method, value_type,
    view_index_method,
};
impl<'a> Generator<'a> {
    pub(super) fn emit_table_state(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
    ) -> Result<TokenStream, String> {
        let receiver = context.receiver;

        let key = owner(op);
        if self.trees.contains_key(key) {
            let method = tree_selection_info_method(key);
            let count = quote!(#receiver.#method(::core::option::Option::None).0);
            return match TableRead::from_operation(op)? {
                TableRead::SelectionCount => Ok(count),
                TableRead::HasSelection => Ok(quote!(#count != 0)),
                _ => Err("unsupported tree selection query".into()),
            };
        }
        if self.elements.get(key).is_some_and(|view| {
            matches!(
                view.require_item_kind(),
                Ok(ItemKind::ListView | ItemKind::GridView | ItemKind::StandardListView)
            )
        }) {
            let method = list_selection_info_method(key);
            return match TableRead::from_operation(op)? {
                TableRead::SelectionCount => Ok(quote!(#receiver.#method(-1).0)),
                TableRead::HasSelection => Ok(quote!(#receiver.#method(-1).0 != 0)),
                _ => Err("unsupported list selection query".into()),
            };
        }
        let snapshot = table_selection_snapshot_method(key);
        let selection = table_selection_field(key);
        let field = table_sort_field(key);
        let sort = quote!(#receiver.__state.#field.get(|| None));
        Ok(match TableRead::from_operation(op)? {
            TableRead::CurrentColumn => {
                quote!(#receiver.#snapshot().current_column_index())
            }
            TableRead::SelectionCount => quote!(#receiver.#snapshot().selection_count()),
            TableRead::HasSelection => quote!(!#receiver.#snapshot().is_empty()),
            TableRead::SelectionActive => quote!(
                #receiver.__state.#selection.dragging() || #receiver.#snapshot().drag_range().is_some()
            ),
            TableRead::SelectionDragging => quote!(#receiver.__state.#selection.dragging()),
            TableRead::SortColumn => {
                quote!(::xrack_runtime::TableSort::column_index(#sort))
            }
            TableRead::SortDescending => {
                quote!(::xrack_runtime::TableSort::is_descending(#sort))
            }
            TableRead::History { redo } => {
                let table = *self.elements.get(key).ok_or("missing history table")?;
                if table_history_item(table)?.is_some() {
                    let method = table_history_method(key, "available");
                    quote!(#receiver.#method(#redo))
                } else {
                    quote!(false)
                }
            }
        })
    }

    pub(super) fn emit_tree_selection_keys(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
    ) -> Result<TokenStream, String> {
        let receiver = context.receiver;

        let method = if op.kind() == OperationKind::TreeSelectionKeys {
            tree_selection_keys_method(owner(op))
        } else {
            list_selection_keys_method(owner(op))
        };
        Ok(quote!(#receiver.#method()))
    }

    pub(super) fn emit_tree_query(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
        value: &str,
    ) -> Result<TokenStream, String> {
        let receiver = context.receiver;
        let arg = |i| self.expr_in(self.operand(op, i)?, context);

        if matches!(value, "is-row-selected" | "is-key-selected") {
            let method = tree_selection_info_method(owner(op));
            let lookup = if value == "is-row-selected" {
                quote!(Row)
            } else {
                quote!(Key)
            };
            let index = arg(0)?;
            return Ok(quote!(#receiver.#method(::core::option::Option::Some(
                        ::xrack_runtime::TreeSelectionLookup::#lookup(#index)
                    )).1));
        }
        let snapshot = tree_snapshot_method(owner(op));
        let key = arg(0)?;
        let method = match value {
            "is-expanded" => quote!(is_expanded),
            "depth" => quote!(query_depth),
            "row-for-key" => quote!(query_row),
            _ => return Err("unknown tree query".into()),
        };
        Ok(quote!({
            let __xr_key = #key;
            #receiver.#snapshot().#method(__xr_key)
        }))
    }

    pub(super) fn emit_view_index(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
        value: &str,
    ) -> Result<TokenStream, String> {
        let receiver = context.receiver;
        let arg = |i| self.expr_in(self.operand(op, i)?, context);

        if value == "view-index-for-key" {
            let method = list_key_index_method(owner(op));
            let key = arg(0)?;
            return Ok(quote!(#receiver.#method(#key)));
        }
        let method = view_index_method(owner(op));
        let index = arg(0)?;
        let direction = xrack_runtime::ViewIndex::parse(value).ok_or("unknown view index query")?;
        let direction = format_ident!("{direction:?}");
        Ok(quote! {
            ::xrack_runtime::ViewIndex::#direction.query(#index, |index, direction| #receiver.#method(index, direction))
        })
    }

    pub(super) fn emit_param(
        &self,
        op: OperationRef<'a>,
        context: ExpressionContext<'_>,
        value: &str,
    ) -> Result<TokenStream, String> {
        let name = parameter_ident(value);
        Ok(
            if context.repeat_parameters || context.combo_option && value == "option-data" {
                quote!(#name())
            } else {
                from_host(quote!(#name.clone()), &value_type(op)?)
            },
        )
    }
}
