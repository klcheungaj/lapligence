use super::*;

#[test]
fn component_record_net_arrays_preserve_cell_and_recursive_member_offsets() {
    let database = {
        let compiled = crate::core::compile::compile_sources_checked(
            &[crate::core::compile::OwnedSource::compilation_unit(
                "record_net_arrays.sv",
                include_str!("../../../../../../tests/fixtures/sim/feature_completion/rtl_001/record_net_arrays.sv"),
            )],
            &crate::core::compile::CompileOpts {
                top: Some("tb".to_owned()),
                ..Default::default()
            },
        )
        .unwrap();
        Db::from_slang(&compiled.snapshot).unwrap()
    };
    database.validate().unwrap();
    let semantic = crate::sim::semantic::SemanticModel::from_db(&database);
    let mut codegen = Codegen::new(&semantic);
    codegen.collect_design().unwrap();
    let mut observed = Vec::new();
    for &node in codegen.design_nodes().iter() {
        if !matches!(database.node_kind(node), NodeKind::ContAssign { .. }) {
            continue;
        }
        let target = database.node(node).children[0];
        let ((_, element), bits) = codegen.array_net_selection(target).unwrap().unwrap();
        assert!(bits.windows(2).all(|pair| pair[0] == pair[1] + 1));
        observed.push((element, bits.len(), *bits.last().unwrap(), bits[0]));
    }
    observed.sort_unstable();
    assert_eq!(
        observed,
        vec![
            (0, 4, 0, 3),
            (0, 8, 4, 11),
            (0, 8, 12, 19),
            (0, 8, 20, 27),
            (1, 4, 0, 3),
            (1, 8, 4, 11),
            (1, 8, 12, 19),
            (1, 8, 20, 27),
        ]
    );
    codegen.build_net_groups().unwrap();
    // Each member has its own driver site, so its adjacent bits share one run.
    // The two 28-bit cells retain all member offsets through eight wide groups.
    let mut widths = codegen
        .model
        .net_groups
        .iter()
        .map(|group| group.width)
        .collect::<Vec<_>>();
    widths.sort_unstable();
    assert_eq!(widths, [4, 4, 8, 8, 8, 8, 8, 8]);
    for (element, signal) in &codegen.model.arrays[0].net_elements {
        let bindings = &codegen.model.signals[*signal].net_alias;
        assert_eq!(bindings.len(), 28, "cell {element}");
        for (offset, width) in [(0, 4), (4, 8), (12, 8), (20, 8)] {
            let member = bindings
                .iter()
                .filter(|binding| {
                    binding.signal_bit >= offset && binding.signal_bit < offset + width
                })
                .collect::<Vec<_>>();
            assert_eq!(member.len(), width as usize);
            let group = member[0].group;
            assert_eq!(codegen.model.net_groups[group].width, width);
            assert!(member.iter().all(|binding| {
                binding.group == group && binding.group_bit == binding.signal_bit - offset
            }));
        }
    }
    codegen.model.validate().unwrap();
}

#[test]
fn selected_cell_range_matches_declared_order_enumeration() {
    let shapes: [&[(i32, i32)]; 4] = [
        &[(0, 5)],
        &[(5, 0)],
        &[(3, 0), (1, 4)],
        &[(0, 2), (2, 0), (-1, 1)],
    ];
    for dims in shapes {
        let every = port_array_index_vectors(dims);
        let mut prefixes: Vec<Vec<i128>> = vec![Vec::new()];
        for depth in 0..dims.len() {
            let (low, high) = (
                dims[depth].0.min(dims[depth].1),
                dims[depth].0.max(dims[depth].1),
            );
            prefixes.extend(
                prefixes
                    .iter()
                    .filter(|prefix| prefix.len() == depth)
                    .flat_map(|prefix| {
                        (i128::from(low) - 1..=i128::from(high) + 1).map(move |index| {
                            let mut next = prefix.clone();
                            next.push(index);
                            next
                        })
                    })
                    .collect::<Vec<_>>(),
            );
        }
        for prefix in &prefixes {
            let mut slices = vec![None];
            if let Some(&(left, right)) = dims.get(prefix.len()) {
                let (low, high) = (i128::from(left.min(right)), i128::from(left.max(right)));
                for from in low - 1..=high + 1 {
                    for to in from..=high + 1 {
                        slices.push(Some((from, to)));
                    }
                }
            }
            for slice in slices {
                let expected = every
                    .iter()
                    .enumerate()
                    .filter(|(_, coordinates)| {
                        coordinates
                            .iter()
                            .zip(prefix)
                            .all(|(coordinate, index)| i128::from(*coordinate) == *index)
                            && slice.is_none_or(|(from, to)| {
                                let coordinate = i128::from(coordinates[prefix.len()]);
                                from <= coordinate && coordinate <= to
                            })
                    })
                    .map(|(linear, _)| linear as u64)
                    .collect::<Vec<_>>();
                let range = net_array_selected_range(dims, prefix, slice).unwrap();
                assert_eq!(
                    range.collect::<Vec<_>>(),
                    expected,
                    "{dims:?} {prefix:?} {slice:?}"
                );
            }
        }
    }
}
