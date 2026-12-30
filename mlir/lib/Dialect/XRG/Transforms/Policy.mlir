// Portable render decisions. Integers represent unsigned counts, bytes or ns.
// Device memory classes match graph::cost::Memory. Only the host checks
// feature support, actual bindings, limits and recording hazards.
module {
  // Return split (0), fragment (1) or compute (2). The host supplies facts
  // from the compiled workgroup and may subsequently compare GPU timings.
  func.func @initial_route(%memory: i32, %shared: i32, %lanes: i32,
                           %traffic: i64, %peak: i32, %replay: i64,
                           %partial: i1, %dispatches: i32, %underfilled: i1) -> i32 {
    %zero = arith.constant 0 : i32
    %one = arith.constant 1 : i32
    %two = arith.constant 2 : i32
    %three = arith.constant 3 : i32
    %min_lanes = arith.constant 16 : i32
    %low = arith.constant 64 : i32
    %high = arith.constant 256 : i32
    %tile = arith.cmpi eq, %memory, %zero : i32
    %unified = arith.cmpi eq, %memory, %one : i32
    %discrete = arith.cmpi eq, %memory, %two : i32
    %cpu = arith.cmpi eq, %memory, %three : i32
    %empty = arith.cmpi eq, %dispatches, %zero : i32
    %over = arith.cmpi ugt, %peak, %shared : i32
    %narrow = arith.cmpi ult, %lanes, %min_lanes : i32
    %blocked = arith.ori %over, %narrow : i1
    %unsupported = arith.ori %blocked, %cpu : i1
    %shallow = arith.select %partial, %one, %zero : i32
    %c0 = arith.constant 0 : i64
    %c3 = arith.constant 3 : i64
    %c4 = arith.constant 4 : i64
    %c2 = arith.constant 2 : i64
    %limit_tile = arith.constant 64 : i64
    %limit_unified = arith.constant 96 : i64
    %limit_discrete = arith.constant 192 : i64
    %limit_unknown = arith.constant 48 : i64
    %limit0 = arith.select %discrete, %limit_discrete, %limit_unknown : i64
    %limit1 = arith.select %unified, %limit_unified, %limit0 : i64
    %limit = arith.select %tile, %limit_tile, %limit1 : i64
    %lo = arith.maxui %lanes, %low : i32
    %clamped = arith.minui %lo, %high : i32
    %threads = arith.extui %clamped : i32 to i64
    %mib_per_256 = arith.constant 4096 : i64
    %scaled = arith.muli %limit, %mib_per_256 : i64
    %full = arith.muli %scaled, %threads : i64
    %half = arith.divui %full, %c2 : i64
    %used = arith.extui %peak : i32 to i64
    %available = arith.extui %shared : i32 to i64
    %used4 = arith.muli %used, %c4 : i64
    %available3 = arith.muli %available, %c3 : i64
    %saturated = arith.cmpi ugt, %used4, %available3 : i64
    %reduce = arith.ori %saturated, %underfilled : i1
    %budget = arith.select %reduce, %half, %full : i64
    %heavy = arith.cmpi ugt, %traffic, %budget : i64
    %choice = arith.select %heavy, %shallow, %two : i32
    %short = arith.cmpi ule, %replay, %c4 : i64
    %route = arith.select %short, %one, %choice : i32
    %no_cost = arith.cmpi eq, %traffic, %c0 : i64
    %kernel = arith.select %no_cost, %two, %route : i32
    %legal = arith.select %unsupported, %shallow, %kernel : i32
    %result = arith.select %empty, %one, %legal : i32
    return %result : i32
  }

  // Raster and tiled multipliers use basis points. Zero rejects the tile.
  func.func @bloom_weights(%memory: i32, %peak: i32, %capacity: i32) -> (i32, i32) {
    %zero = arith.constant 0 : i32
    %one = arith.constant 1 : i32
    %two = arith.constant 2 : i32
    %three = arith.constant 3 : i32
    %tile = arith.cmpi eq, %memory, %zero : i32
    %unified = arith.cmpi eq, %memory, %one : i32
    %discrete = arith.cmpi eq, %memory, %two : i32
    %cpu = arith.cmpi eq, %memory, %three : i32
    %base = arith.constant 10000 : i32
    %gpu_r = arith.constant 11500 : i32
    %cpu_r = arith.constant 7000 : i32
    %unified_t = arith.constant 10600 : i32
    %gpu_t = arith.constant 9000 : i32
    %cpu_t = arith.constant 20000 : i32
    %r0 = arith.select %discrete, %gpu_r, %base : i32
    %raster = arith.select %cpu, %cpu_r, %r0 : i32
    %t0 = arith.select %tile, %base, %gpu_r : i32
    %t1 = arith.select %unified, %unified_t, %t0 : i32
    %t2 = arith.select %discrete, %gpu_t, %t1 : i32
    %t3 = arith.select %cpu, %cpu_t, %t2 : i32
    %used = arith.extui %peak : i32 to i64
    %total = arith.extui %capacity : i32 to i64
    %c3 = arith.constant 3 : i64
    %c4 = arith.constant 4 : i64
    %used4 = arith.muli %used, %c4 : i64
    %total3 = arith.muli %total, %c3 : i64
    %near = arith.cmpi ugt, %used4, %total3 : i64
    %c5 = arith.constant 5 : i32
    %penalty = arith.divui %t3, %c5 : i32
    %adjusted = arith.addi %t3, %penalty : i32
    %weighted = arith.select %near, %adjusted, %t3 : i32
    %fits = arith.cmpi ule, %peak, %capacity : i32
    %compute = arith.select %fits, %weighted, %zero : i32
    return %raster, %compute : i32, i32
  }

  func.func @workgroup(%memory: i32, %lanes: i32, %wave: i32) -> (i32, i32) {
    %gpu = arith.constant 2 : i32
    %c8 = arith.constant 8 : i32
    %c4 = arith.constant 4 : i32
    %c16 = arith.constant 16 : i32
    %c32 = arith.constant 32 : i32
    %c128 = arith.constant 128 : i32
    %known = arith.cmpi ule, %memory, %gpu : i32
    %enough = arith.cmpi uge, %lanes, %c128 : i32
    %capable = arith.andi %known, %enough : i1
    %discrete = arith.cmpi eq, %memory, %gpu : i32
    %large = arith.cmpi uge, %wave, %c32 : i32
    %wide = arith.ori %discrete, %large : i1
    %width = arith.select %wide, %c32, %c16 : i32
    %x = arith.select %capable, %width, %c8 : i32
    %y = arith.select %capable, %c4, %c8 : i32
    return %x, %y : i32, i32
  }

  func.func @frontier_budget(%cpu: i1, %tile: i1, %discrete: i1) -> i32 {
    %software = arith.constant 32 : i32
    %tiled = arith.constant 48 : i32
    %dedicated = arith.constant 96 : i32
    %other = arith.constant 64 : i32
    %gpu = arith.select %discrete, %dedicated, %other : i32
    %resident = arith.select %tile, %tiled, %gpu : i32
    %budget = arith.select %cpu, %software, %resident : i32
    return %budget : i32
  }

  // Charge a quadratic spill penalty. Shared texture reads can discount
  // the code size penalty by up to half when the live frontier is narrow.
  func.func @prefer_fused(%expressions: i32, %saved: i32, %samples: i32,
                          %peak: i32, %budget: i32) -> i1 {
    %zero = arith.constant 0 : i32
    %limit = arith.constant 1024 : i32
    %one = arith.constant 1 : i64
    %two = arith.constant 2 : i64
    %eight = arith.constant 8 : i64
    %sample_cost = arith.constant 16 : i64
    %fixed = arith.constant 64 : i64
    %shared = arith.extui %saved : i32 to i64
    %loads = arith.extui %samples : i32 to i64
    %load_cost = arith.muli %loads, %sample_cost : i64
    %eliminated = arith.addi %shared, %load_cost : i64
    %gain = arith.addi %eliminated, %fixed : i64
    %total = arith.maxui %expressions, %limit : i32
    %delta = arith.subi %total, %limit : i32
    %big = arith.extui %delta : i32 to i64
    %excess = arith.divui %big, %eight : i64
    %usage = arith.maxui %peak, %budget : i32
    %over = arith.subi %usage, %budget : i32
    %spill = arith.extui %over : i32 to i64
    %cost = arith.muli %spill, %spill : i64
    %free = arith.subi %usage, %peak : i32
    %dedup = arith.cmpi ugt, %samples, %zero : i32
    %eligible = arith.select %dedup, %free, %zero : i32
    %room = arith.extui %eligible : i32 to i64
    %cap = arith.extui %budget : i32 to i64
    %weight = arith.muli %excess, %room : i64
    %twice = arith.muli %cap, %two : i64
    %denom = arith.maxui %twice, %one : i64
    %relief = arith.divui %weight, %denom : i64
    %adjusted = arith.subi %excess, %relief : i64
    %pressure = arith.addi %cost, %adjusted : i64
    %fuse = arith.cmpi uge, %gain, %pressure : i64
    return %fuse : i1
  }

  // The executor expands legal orders. The compiler decides which searches
  // to run and how to rank each prefix and fully verified allocation.
  func.func @order_search(%tasks: i64, %resources: i64, %timed: i1) -> (i32, i1, i1) {
    %min = arith.constant 3 : i64
    %pair = arith.constant 2 : i64
    %bits = arith.constant 64 : i64
    %classes = arith.constant 256 : i64
    %width = arith.constant 12 : i32
    %none = arith.constant 0 : i32
    %branch = arith.cmpi uge, %tasks, %min : i64
    %short = arith.cmpi ule, %tasks, %bits : i64
    %small = arith.cmpi ule, %resources, %classes : i64
    %bounded = arith.andi %short, %small : i1
    %beam = arith.andi %branch, %bounded : i1
    %count = arith.select %beam, %width, %none : i32
    %pressure = arith.xori %beam, %branch : i1
    %multi = arith.cmpi uge, %tasks, %pair : i64
    %critical = arith.andi %timed, %multi : i1
    return %count, %pressure, %critical : i32, i1, i1
  }

  // Use the high half for allocated bytes, then current residency.
  // The final tie-breaker is the integral of live bytes over the prefix.
  func.func @beam_key(%allocated: i64, %resident: i64, %area: i128) -> (i128, i128) {
    %shift = arith.constant 18446744073709551616 : i128
    %hi = arith.extui %allocated : i64 to i128
    %lo = arith.extui %resident : i64 to i128
    %scaled = arith.muli %hi, %shift : i128
    %key = arith.ori %scaled, %lo : i128
    return %key, %area : i128, i128
  }

  // Bias the signed release-minus-claim delta to an unsigned sort key.
  func.func @release_key(%claim: i128, %release: i128) -> (i128, i128) {
    %bias = arith.constant 170141183460469231731687303715884105728 : i128
    %top = arith.addi %bias, %release : i128
    %key = arith.subi %top, %claim : i128
    return %key, %release : i128, i128
  }

  // Strict improvement only. With no GPU measurements, both time and area
  // are zero, so the first order survives equal physical allocations.
  func.func @prefer_order(%best_time: i64, %best_bytes: i64, %best_area: i128,
                          %time: i64, %bytes: i64, %area: i128, %cap: i64) -> i1 {
    %valid = arith.cmpi ule, %bytes, %cap : i64
    %over = arith.cmpi ugt, %best_bytes, %cap : i64
    %faster = arith.cmpi ult, %time, %best_time : i64
    %tie = arith.cmpi eq, %time, %best_time : i64
    %smaller = arith.cmpi ult, %bytes, %best_bytes : i64
    %same = arith.cmpi eq, %bytes, %best_bytes : i64
    %lower = arith.cmpi ult, %area, %best_area : i128
    %pressure = arith.andi %same, %lower : i1
    %efficient = arith.ori %smaller, %pressure : i1
    %break = arith.andi %tie, %efficient : i1
    %better = arith.ori %faster, %break : i1
    %prefer = arith.ori %over, %better : i1
    %accept = arith.andi %valid, %prefer : i1
    return %accept : i1
  }
}
