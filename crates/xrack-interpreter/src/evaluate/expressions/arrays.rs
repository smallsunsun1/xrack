use super::*;

impl Instance {
    pub(super) fn eval_hit_3d_array(&self, items: &[Expr], args: &[Value]) -> Result<Value> {
        Ok(Value::Hit3DList(
            items
                .iter()
                .map(|item| match self.evaluate(item, args)? {
                    Value::Hit3D(hit) => Ok(hit),
                    _ => Err(evaluation("hit list item requires hit3d")),
                })
                .collect::<Result<Vec<_>>>()?
                .into(),
        ))
    }

    pub(super) fn eval_physics_contact_3d_array(
        &self,
        items: &[Expr],
        args: &[Value],
    ) -> Result<Value> {
        Ok(Value::PhysicsContact3DList(
            items
                .iter()
                .map(|item| match self.evaluate(item, args)? {
                    Value::PhysicsContact3D(contact) => Ok(contact),
                    _ => Err(evaluation(
                        "physics contact list item requires physicscontact3d",
                    )),
                })
                .collect::<Result<Vec<_>>>()?
                .into(),
        ))
    }

    pub(super) fn eval_physics_hit_3d_array(
        &self,
        items: &[Expr],
        args: &[Value],
    ) -> Result<Value> {
        Ok(Value::PhysicsHit3DList(
            items
                .iter()
                .map(|item| match self.evaluate(item, args)? {
                    Value::PhysicsHit3D(contact) => Ok(contact),
                    _ => Err(evaluation("physics hit list item requires physicshit3d")),
                })
                .collect::<Result<Vec<_>>>()?
                .into(),
        ))
    }

    pub(super) fn eval_array(&self, items: &[Expr], args: &[Value]) -> Result<Value> {
        Ok(Value::StringModel(xrack_runtime::VecModel::from(
            self.arguments(items, args)?
                .into_iter()
                .map(|item| match item {
                    Value::String(text) => Ok(text),
                    _ => Err(evaluation("invalid string list item")),
                })
                .collect::<Result<Vec<_>>>()?,
        )))
    }
}
