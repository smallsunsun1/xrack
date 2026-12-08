use cache_relay_ui::CacheRelay;
use loot_probe_ui::LootProbe;
use xrack_interpreter::{Instance, Program};
use xrack_runtime::Value;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn interpret(name: &str, file: &str, source: &str) -> TestResult<Instance> {
    let path = format!("examples/relay-outpost/{file}");
    let preview = xrack_compiler::prepare_preview(source, &path, Default::default())?;
    let (program, _) = Program::from_module_with_file_resources(&preview.module, &path, None)?;
    Ok(program.create(name)?)
}

fn compare(live: &Instance, properties: &[(&str, Value)]) -> TestResult {
    for (name, value) in properties {
        assert_eq!(live.get(name)?, *value, "{name}");
    }
    assert_eq!(live.take_error(), None);
    Ok(())
}

fn probe() -> TestResult<Instance> {
    interpret("LootProbe", "loot-probe.xr", include_str!("loot-probe.xr"))
}

fn roll(aot: &mut LootProbe, live: &Instance, draws: i64, expected: &str) -> TestResult {
    aot.invoke_roll(draws);
    live.invoke("roll", &[draws.into()])?;
    assert_eq!(aot.get_result(), expected);
    compare(
        live,
        &[
            ("result", aot.get_result().into()),
            ("draws", aot.get_draws().into()),
            ("empty", aot.get_empty().into()),
            ("quantity-a", aot.get_quantity_a().into()),
            ("quantity-b", aot.get_quantity_b().into()),
            ("first-item", aot.get_first_item().into()),
            ("rng-state", aot.get_rng_state().into()),
        ],
    )
}

#[test]
fn seeded_tables_replay_and_failed_rolls_leave_the_generator_unchanged() -> TestResult {
    let live = probe()?;
    let mut aot = LootProbe::new();
    aot.invoke_seed(7);
    live.invoke("seed", &[7_i64.into()])?;
    assert_eq!(aot.get_rng_state(), 7);

    for invalid in [1, 3] {
        aot.set_shape(invalid);
        live.set("shape", invalid.into())?;
        roll(&mut aot, &live, 1, "table")?;
        assert_eq!(aot.get_rng_state(), 7);
    }
    aot.set_shape(2);
    live.set("shape", 2_i64.into())?;
    roll(&mut aot, &live, 2, "overflow")?;
    assert_eq!(
        (aot.get_rng_state(), aot.get_quantity_a(), aot.get_draws()),
        (7, 0, 0)
    );

    aot.set_shape(0);
    live.set("shape", 0_i64.into())?;
    aot.set_without(true);
    live.set("without", true.into())?;
    roll(&mut aot, &live, 4, "draws")?;
    assert_eq!(aot.get_rng_state(), 7);
    roll(&mut aot, &live, 3, "rolled")?;
    assert_eq!(
        (aot.get_draws(), aot.get_empty(), aot.get_quantity_b()),
        (3, 1, 1)
    );
    let result = (
        aot.get_quantity_a(),
        aot.get_first_item(),
        aot.get_rng_state(),
    );
    assert!((2..=3).contains(&result.0));
    assert!(aot.invoke_restore(7));
    assert_eq!(live.invoke("restore", &[7_i64.into()])?, Some(true.into()));
    roll(&mut aot, &live, 3, "rolled")?;
    assert_eq!(
        (
            aot.get_quantity_a(),
            aot.get_first_item(),
            aot.get_rng_state()
        ),
        result
    );

    aot.set_without(false);
    live.set("without", false.into())?;
    roll(&mut aot, &live, 64, "rolled")?;
    assert!(aot.get_empty() > 0);
    assert!(aot.get_quantity_a() > 3 && aot.get_quantity_b() > 1);
    Ok(())
}

fn publish(aot: &mut LootProbe, live: &Instance, count: i64) -> TestResult<i64> {
    let ticket = aot.invoke_publish(count);
    assert_eq!(
        live.invoke("publish", &[count.into()])?,
        Some(ticket.into())
    );
    Ok(ticket)
}

fn claim(aot: &mut LootProbe, live: &Instance, ticket: i64, expected: &str) -> TestResult {
    aot.invoke_claim(ticket);
    live.invoke("claim", &[ticket.into()])?;
    assert_eq!(aot.get_claim_result(), expected);
    compare(
        live,
        &[
            ("claim-result", aot.get_claim_result().into()),
            ("ticket", aot.get_ticket().into()),
            ("pending-count", aot.get_pending_count().into()),
            ("receipts", aot.get_receipts().into()),
            ("stock-a", aot.get_stock_a().into()),
        ],
    )
}

#[test]
fn failed_pickups_keep_the_payload_and_issued_tickets_can_only_be_used_once() -> TestResult {
    let live = probe()?;
    let mut aot = LootProbe::new();
    assert_eq!(publish(&mut aot, &live, 0)?, 0);
    aot.invoke_fill();
    live.invoke("fill", &[])?;
    let first = publish(&mut aot, &live, 2)?;
    assert!(first > 0);
    assert_eq!(publish(&mut aot, &live, 1)?, 0);
    claim(&mut aot, &live, first + 1, "stale")?;
    claim(&mut aot, &live, first, "full")?;
    assert_eq!(
        (
            aot.get_ticket(),
            aot.get_pending_count(),
            aot.get_receipts()
        ),
        (first, 1, 0)
    );

    aot.invoke_unload();
    live.invoke("unload", &[])?;
    claim(&mut aot, &live, first, "claimed")?;
    assert_eq!(
        (
            aot.get_stock_a(),
            aot.get_receipts(),
            aot.get_pending_count()
        ),
        (2, 1, 0)
    );
    claim(&mut aot, &live, first, "stale")?;
    let second = publish(&mut aot, &live, 1)?;
    assert!(second > first);
    aot.invoke_clear();
    live.invoke("clear", &[])?;
    claim(&mut aot, &live, second, "stale")?;
    let third = publish(&mut aot, &live, 1)?;
    assert!(third > second);
    claim(&mut aot, &live, third, "claimed")?;
    assert_eq!((aot.get_stock_a(), aot.get_receipts()), (3, 2));
    Ok(())
}

#[test]
fn cache_relay_replays_the_same_reward_without_losing_it_to_capacity() -> TestResult {
    let live = interpret(
        "CacheRelay",
        "cache-relay.xr",
        include_str!("cache-relay.xr"),
    )?;
    let mut aot = CacheRelay::new();
    let check = |aot: &CacheRelay| {
        compare(
            &live,
            &[
                ("ticket", aot.get_ticket().into()),
                ("reward", aot.get_reward().into()),
                ("amount", aot.get_amount().into()),
                ("receipts", aot.get_receipts().into()),
                ("crystal", aot.get_crystal().into()),
                ("status", aot.get_status().into()),
            ],
        )
    };

    aot.invoke_reset();
    live.invoke("reset", &[])?;
    aot.invoke_roll();
    live.invoke("roll", &[])?;
    assert_eq!(aot.get_reward(), "crystal");
    let count = aot.get_amount();
    let ticket = aot.get_ticket();
    assert!(ticket > 0);
    check(&aot)?;

    aot.invoke_collect();
    live.invoke("collect", &[])?;
    assert_eq!(aot.get_status(), "Pack full");
    assert_eq!(aot.get_ticket(), ticket);
    check(&aot)?;

    aot.invoke_release_ballast();
    live.invoke("release-ballast", &[])?;
    aot.invoke_collect();
    live.invoke("collect", &[])?;
    assert_eq!((aot.get_receipts(), aot.get_crystal()), (1, count));
    check(&aot)?;

    aot.invoke_reset();
    live.invoke("reset", &[])?;
    aot.invoke_roll();
    live.invoke("roll", &[])?;
    assert_eq!(aot.get_amount(), count);
    assert!(aot.get_ticket() > ticket);
    check(&aot)
}
