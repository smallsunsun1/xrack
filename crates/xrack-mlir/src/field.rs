//! Check the type and operation before either backend binds a field.
use crate::OperationRef;
use xrack_syntax::field::BuiltinField;

impl OperationRef<'_> {
    pub fn builtin_field(self) -> Result<BuiltinField, String> {
        let input = self.operand(0).ok_or("missing built-in field operand")?;
        let owner = input
            .xr_type()
            .map_err(|error| format!("unknown {error} for built-in field operand"))?;
        let name = self.attr("value")?;
        let declaration = owner
            .builtin_field(name)
            .ok_or_else(|| format!("{} has no field `{name}`", owner.name()))?;
        let result = self.result(0).ok_or("missing built-in field result")?;
        if self.name().strip_prefix("xr.") != Some(declaration.operation)
            || result.xr_type()? != declaration.ty
        {
            return Err(format!(
                "incorrect operation or result type for field `{name}`"
            ));
        }
        Ok(declaration)
    }
}
