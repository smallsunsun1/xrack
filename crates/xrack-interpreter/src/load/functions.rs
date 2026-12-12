//! Decode functions used in expressions.
use super::{
    GradientRef, Loader, Op, OperationKind, Parameter, TranslationRef, attribute, invalid, operand,
    static_cache,
};
use crate::{Expression, Result, StateSelector, Value};

impl<'m> Loader<'m> {
    pub(super) fn decode_model_filter(
        &mut self,
        op: Op<'m>,
        parameters: &[Parameter],
    ) -> Result<Expression> {
        let argument = |this: &mut Self, index| this.expression(operand(op, index)?, parameters);
        let spelling = || attribute(op, "value");
        Ok(Expression::ModelProjection {
            model: argument(self, 0)?,
            field: spelling()?.split('.').map(str::to_owned).collect(),
            option: argument(self, 1)?,
            filter: op.kind() != OperationKind::ModelSortBy,
            exact: op.kind() == OperationKind::ModelLookup,
        })
    }
    pub(super) fn decode_source_directory(&mut self, op: Op<'m>) -> Result<Expression> {
        let (source, absolute, web) =
            xrack_resources::visual::canvas_source_paths(op, &self.assets.entry_file);
        let directory = if cfg!(all(target_arch = "wasm32", target_os = "unknown")) {
            web
        } else {
            xrack_runtime::canvas_source_directory(&source, &absolute)
        };
        Ok(Expression::Literal(Value::String(directory)))
    }
    pub(super) fn decode_system_color_scheme(&mut self, op: Op<'m>) -> Result<Expression> {
        Ok(Expression::SystemAppearance(
            xrack_syntax::builtins::SystemAppearanceProperty::from_operation_kind(op.kind())
                .ok_or_else(|| invalid(op, "unknown system appearance operation"))?,
        ))
    }
    pub(super) fn decode_linear_gradient(
        &mut self,
        op: Op<'m>,
        parameters: &[Parameter],
    ) -> Result<Expression> {
        let GradientRef { angle, stops } =
            GradientRef::from_operation(op).map_err(|error| invalid(op, error))?;
        let angle = angle
            .map(|value| self.expression(value, parameters))
            .transpose()?;
        let stops = stops
            .into_iter()
            .map(|(color, offset)| {
                Ok((
                    self.expression(color, parameters)?,
                    self.expression(offset, parameters)?,
                ))
            })
            .collect::<Result<_>>()?;
        let cache = if self.use_visual_plan {
            GradientRef::static_group(op)
                .map(|group| static_cache(Some(group), &self.assets.gradients))
        } else {
            None
        };
        Ok(Expression::Gradient {
            angle,
            stops,
            cache,
        })
    }
    pub(super) fn decode_state_select(
        &mut self,
        op: Op<'m>,
        parameters: &[Parameter],
    ) -> Result<Expression> {
        let conditions = self.expression_arguments(op, parameters)?;
        let index = self.selectors.len();
        let owner = attribute(op, "owner")?;
        self.selectors.push(StateSelector {
            owner: owner.into(),
            conditions,
            persistent: self.analysis.persistent_state_selectors.contains_key(owner),
        });
        Ok(Expression::StateSelect(index))
    }
    pub(super) fn decode_translate(
        &mut self,
        op: Op<'m>,
        parameters: &[Parameter],
    ) -> Result<Expression> {
        let translation = TranslationRef::from_operation(op).map_err(|error| invalid(op, error))?;
        Ok(Expression::Translate {
            id: translation.id.to_owned(),
            arguments: translation
                .arguments
                .into_iter()
                .map(|(name, value)| Ok((name.to_owned(), self.expression(value, parameters)?)))
                .collect::<Result<_>>()?,
        })
    }
    pub(super) fn decode_markdown(&mut self, op: Op<'m>) -> Result<Expression> {
        let spelling = || attribute(op, "value");
        Ok(Expression::Literal(Value::StyledText(
            self.assets
                .markdown
                .get(spelling()?)
                .ok_or_else(|| invalid(op, "unresolved Markdown literal"))?
                .clone(),
        )))
    }
}
