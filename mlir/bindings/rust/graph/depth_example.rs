use xrg_plans::graph::{Op, RenderGraph};

#[cfg_attr(test, test)]
fn depth_reduction() -> Result<(), String> {
    let mut graph = RenderGraph::default();
    let depth = graph.add("depth", Op::Task, &[])?;
    let reduced = graph.add("reduce", Op::DepthInterval, &[depth])?;
    graph.output(reduced)?;
    assert_eq!(graph.count(), 2);
    assert!(
        graph
            .add("two sources", Op::Filter, &[depth, reduced])
            .is_err()
    );
    Ok(())
}
