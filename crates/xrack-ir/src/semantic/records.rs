use super::*;

pub(super) fn validate_records(doc: &ast::Document) -> Result<BTreeMap<&str, &ast::RecordDef>> {
    let mut names: BTreeSet<_> = doc.components.iter().map(|c| rust_name(&c.name)).collect();
    let mut records = BTreeMap::new();
    for record in &doc.records {
        check_name(&record.name, record.span)?;
        if Type::parse(&record.name).is_some()
            || is_builtin(&record.name)
            || !names.insert(rust_name(&record.name))
        {
            return fail(
                record.span,
                format!("duplicate or reserved record `{}`", record.name),
            );
        }
        let mut variants = BTreeSet::new();
        for variant in &record.variants {
            check_name(&variant.name, variant.span)?;
            validate_record_fields(&variant.fields)?;
            if let Some(field) = variant
                .fields
                .iter()
                .find(|field| field.name == ast::ENUM_TAG_FIELD)
            {
                return fail(
                    field.span,
                    "enum payload field name discriminant is reserved",
                );
            }
            if !variants.insert(rust_name(&variant.name)) {
                return fail(
                    variant.span,
                    format!("duplicate enum variant {}", variant.name),
                );
            }
        }
        validate_record_fields(&record.fields)?;
        if record.fields.is_empty() {
            return fail(record.span, "record must declare at least one field");
        }
        records.insert(record.name.as_str(), record);
    }
    let mut layouts = Dependencies::new();
    for record in &doc.records {
        let mut fields = Vec::new();
        for field in record
            .fields
            .iter()
            .chain(record.variants.iter().flat_map(|variant| &variant.fields))
        {
            if let Type::Record(name) | Type::RecordList(name) = &field.ty {
                if !records.contains_key(name.as_ref()) {
                    return fail(field.span, format!("unknown record type `{name}`"));
                }
                fields.push(name.to_string());
            }
        }
        layouts.insert(record.name.clone(), (record.span, fields));
    }
    check_cycles(&layouts, "record layout")?;
    Ok(records)
}

fn validate_record_fields(record_fields: &[ast::RecordField]) -> Result<()> {
    let mut fields = BTreeSet::new();
    for field in record_fields {
        check_name(&field.name, field.span)?;
        if !fields.insert(rust_name(&field.name)) {
            return fail(
                field.span,
                format!("duplicate record field `{}`", field.name),
            );
        }
        if matches!(
            field.ty,
            Type::DateList
                | Type::Hit3DList
                | Type::PhysicsContact3DList
                | Type::PhysicsHit3DList
                | Type::TouchPoints
                | Type::GradientStop
                | Type::Percent
        ) {
            return fail(field.span, "unsupported record field type");
        }
    }
    Ok(())
}

pub(super) fn record_field_type(
    records: &BTreeMap<&str, &ast::RecordDef>,
    record: &str,
    path: &str,
) -> Option<Type> {
    let mut fields = path.split('.').peekable();
    let mut schema = *records.get(record)?;
    while let Some(name) = fields.next() {
        if !schema.variants.is_empty() {
            return None;
        }
        let field = schema.fields.iter().find(|field| field.name == name)?;
        if fields.peek().is_none() {
            return Some(field.ty.clone());
        }
        let Type::Record(next) = &field.ty else {
            return None;
        };
        schema = *records.get(next.as_ref())?;
    }
    None
}
