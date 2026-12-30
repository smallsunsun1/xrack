// Generated from XRG Policy.mlir by //mlir/xrg:xrg-policy. Do not edit.

#[rustfmt::skip]
#[inline]
#[allow(clippy::too_many_arguments)]
pub fn initial_route(v0: u32, v1: u32, v2: u32, v3: u64, v4: u32, v5: u64, v6: bool, v7: u32, v8: bool) -> u32 {
    let v9: u32 = 0;
    let v10: u32 = 1;
    let v11: u32 = 2;
    let v12: u32 = 3;
    let v13: u32 = 16;
    let v14: u32 = 64;
    let v15: u32 = 256;
    let v16: bool = v0 == v9;
    let v17: bool = v0 == v10;
    let v18: bool = v0 == v11;
    let v19: bool = v0 == v12;
    let v20: bool = v7 == v9;
    let v21: bool = v4 > v1;
    let v22: bool = v2 < v13;
    let v23: bool = v21 | v22;
    let v24: bool = v23 | v19;
    let v25: u32 = if v6 { v10 } else { v9 };
    let v26: u64 = 0;
    let v27: u64 = 3;
    let v28: u64 = 4;
    let v29: u64 = 2;
    let v30: u64 = 64;
    let v31: u64 = 96;
    let v32: u64 = 192;
    let v33: u64 = 48;
    let v34: u64 = if v18 { v32 } else { v33 };
    let v35: u64 = if v17 { v31 } else { v34 };
    let v36: u64 = if v16 { v30 } else { v35 };
    let v37: u32 = v2.max(v14);
    let v38: u32 = v37.min(v15);
    let v39: u64 = u64::from(v38);
    let v40: u64 = 4096;
    let v41: u64 = v36.wrapping_mul(v40);
    let v42: u64 = v41.wrapping_mul(v39);
    let v43: u64 = v42 / v29;
    let v44: u64 = u64::from(v4);
    let v45: u64 = u64::from(v1);
    let v46: u64 = v44.wrapping_mul(v28);
    let v47: u64 = v45.wrapping_mul(v27);
    let v48: bool = v46 > v47;
    let v49: bool = v48 | v8;
    let v50: u64 = if v49 { v43 } else { v42 };
    let v51: bool = v3 > v50;
    let v52: u32 = if v51 { v25 } else { v11 };
    let v53: bool = v5 <= v28;
    let v54: u32 = if v53 { v10 } else { v52 };
    let v55: bool = v3 == v26;
    let v56: u32 = if v55 { v11 } else { v54 };
    let v57: u32 = if v24 { v25 } else { v56 };
    let v58: u32 = if v20 { v10 } else { v57 };
    v58
}

#[rustfmt::skip]
#[inline]
pub fn bloom_weights(v0: u32, v1: u32, v2: u32) -> (u32, u32) {
    let v3: u32 = 0;
    let v4: u32 = 1;
    let v5: u32 = 2;
    let v6: u32 = 3;
    let v7: bool = v0 == v3;
    let v8: bool = v0 == v4;
    let v9: bool = v0 == v5;
    let v10: bool = v0 == v6;
    let v11: u32 = 10000;
    let v12: u32 = 11500;
    let v13: u32 = 7000;
    let v14: u32 = 10600;
    let v15: u32 = 9000;
    let v16: u32 = 20000;
    let v17: u32 = if v9 { v12 } else { v11 };
    let v18: u32 = if v10 { v13 } else { v17 };
    let v19: u32 = if v7 { v11 } else { v12 };
    let v20: u32 = if v8 { v14 } else { v19 };
    let v21: u32 = if v9 { v15 } else { v20 };
    let v22: u32 = if v10 { v16 } else { v21 };
    let v23: u64 = u64::from(v1);
    let v24: u64 = u64::from(v2);
    let v25: u64 = 3;
    let v26: u64 = 4;
    let v27: u64 = v23.wrapping_mul(v26);
    let v28: u64 = v24.wrapping_mul(v25);
    let v29: bool = v27 > v28;
    let v30: u32 = 5;
    let v31: u32 = v22 / v30;
    let v32: u32 = v22.wrapping_add(v31);
    let v33: u32 = if v29 { v32 } else { v22 };
    let v34: bool = v1 <= v2;
    let v35: u32 = if v34 { v33 } else { v3 };
    (v18, v35)
}

#[rustfmt::skip]
#[inline]
pub fn workgroup(v0: u32, v1: u32, v2: u32) -> (u32, u32) {
    let v3: u32 = 2;
    let v4: u32 = 8;
    let v5: u32 = 4;
    let v6: u32 = 16;
    let v7: u32 = 32;
    let v8: u32 = 128;
    let v9: bool = v0 <= v3;
    let v10: bool = v1 >= v8;
    let v11: bool = v9 & v10;
    let v12: bool = v0 == v3;
    let v13: bool = v2 >= v7;
    let v14: bool = v12 | v13;
    let v15: u32 = if v14 { v7 } else { v6 };
    let v16: u32 = if v11 { v15 } else { v4 };
    let v17: u32 = if v11 { v5 } else { v4 };
    (v16, v17)
}

#[rustfmt::skip]
#[inline]
pub fn frontier_budget(v0: bool, v1: bool, v2: bool) -> u32 {
    let v3: u32 = 32;
    let v4: u32 = 48;
    let v5: u32 = 96;
    let v6: u32 = 64;
    let v7: u32 = if v2 { v5 } else { v6 };
    let v8: u32 = if v1 { v4 } else { v7 };
    let v9: u32 = if v0 { v3 } else { v8 };
    v9
}

#[rustfmt::skip]
#[inline]
pub fn prefer_fused(v0: u32, v1: u32, v2: u32, v3: u32, v4: u32) -> bool {
    let v5: u32 = 0;
    let v6: u32 = 1024;
    let v7: u64 = 1;
    let v8: u64 = 2;
    let v9: u64 = 8;
    let v10: u64 = 16;
    let v11: u64 = 64;
    let v12: u64 = u64::from(v1);
    let v13: u64 = u64::from(v2);
    let v14: u64 = v13.wrapping_mul(v10);
    let v15: u64 = v12.wrapping_add(v14);
    let v16: u64 = v15.wrapping_add(v11);
    let v17: u32 = v0.max(v6);
    let v18: u32 = v17.wrapping_sub(v6);
    let v19: u64 = u64::from(v18);
    let v20: u64 = v19 / v9;
    let v21: u32 = v3.max(v4);
    let v22: u32 = v21.wrapping_sub(v4);
    let v23: u64 = u64::from(v22);
    let v24: u64 = v23.wrapping_mul(v23);
    let v25: u32 = v21.wrapping_sub(v3);
    let v26: bool = v2 > v5;
    let v27: u32 = if v26 { v25 } else { v5 };
    let v28: u64 = u64::from(v27);
    let v29: u64 = u64::from(v4);
    let v30: u64 = v20.wrapping_mul(v28);
    let v31: u64 = v29.wrapping_mul(v8);
    let v32: u64 = v31.max(v7);
    let v33: u64 = v30 / v32;
    let v34: u64 = v20.wrapping_sub(v33);
    let v35: u64 = v24.wrapping_add(v34);
    let v36: bool = v16 >= v35;
    v36
}

#[rustfmt::skip]
#[inline]
pub fn order_search(v0: u64, v1: u64, v2: bool) -> (u32, bool, bool) {
    let v3: u64 = 3;
    let v4: u64 = 2;
    let v5: u64 = 64;
    let v6: u64 = 256;
    let v7: u32 = 12;
    let v8: u32 = 0;
    let v9: bool = v0 >= v3;
    let v10: bool = v0 <= v5;
    let v11: bool = v1 <= v6;
    let v12: bool = v10 & v11;
    let v13: bool = v9 & v12;
    let v14: u32 = if v13 { v7 } else { v8 };
    let v15: bool = v13 ^ v9;
    let v16: bool = v0 >= v4;
    let v17: bool = v2 & v16;
    (v14, v15, v17)
}

#[rustfmt::skip]
#[inline]
pub fn beam_key(v0: u64, v1: u64, v2: u128) -> (u128, u128) {
    let v3: u128 = 18446744073709551616;
    let v4: u128 = u128::from(v0);
    let v5: u128 = u128::from(v1);
    let v6: u128 = v4.wrapping_mul(v3);
    let v7: u128 = v6 | v5;
    (v7, v2)
}

#[rustfmt::skip]
#[inline]
pub fn release_key(v0: u128, v1: u128) -> (u128, u128) {
    let v2: u128 = 170141183460469231731687303715884105728;
    let v3: u128 = v2.wrapping_add(v1);
    let v4: u128 = v3.wrapping_sub(v0);
    (v4, v1)
}

#[rustfmt::skip]
#[inline]
pub fn prefer_order(v0: u64, v1: u64, v2: u128, v3: u64, v4: u64, v5: u128, v6: u64) -> bool {
    let v7: bool = v4 <= v6;
    let v8: bool = v1 > v6;
    let v9: bool = v3 < v0;
    let v10: bool = v3 == v0;
    let v11: bool = v4 < v1;
    let v12: bool = v4 == v1;
    let v13: bool = v5 < v2;
    let v14: bool = v12 & v13;
    let v15: bool = v11 | v14;
    let v16: bool = v10 & v15;
    let v17: bool = v9 | v16;
    let v18: bool = v8 | v17;
    let v19: bool = v7 & v18;
    v19
}
