//! Keep the standalone Cargo operation catalog in lockstep with TableGen.
use std::collections::BTreeSet;
use xrack_syntax::operation::OperationKind;

#[test]
fn every_dialect_operation_has_one_kind_and_the_correct_expression_trait() {
    let mut seen = BTreeSet::new();
    for def in include_str!("../../../include/xrack/Dialect/XR/IR/Xrack.td")
        .split("def XR_")
        .skip(1)
    {
        let (symbol, body) = def.split_once(':').unwrap();
        let Some(variant) = symbol.trim().strip_suffix("Op") else {
            continue;
        };
        let (class, args) = body.split_once('<').unwrap();
        let mnemonic = args.split('"').nth(1).unwrap();
        let name = format!("xr.{mnemonic}");
        let kind = OperationKind::parse(&name);
        assert_eq!(format!("{kind:?}"), variant, "{name}");
        assert_eq!(kind.name(), name);
        assert_eq!(
            kind.is_expression(),
            class.trim() == "XR_ExpressionOp",
            "{name}"
        );
        assert!(seen.insert(kind), "duplicate operation {name}");
    }
    assert_eq!(seen, OperationKind::ALL.iter().copied().collect());
    assert_eq!(OperationKind::parse("other.read"), OperationKind::Unknown);
}
