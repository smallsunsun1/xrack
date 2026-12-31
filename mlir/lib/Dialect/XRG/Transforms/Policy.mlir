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

  // Unprofiled recording order in PlanFrame. A recording region and the
  // declaration index are the outer and inner tie-breakers respectively.
  func.func @recording_key(%claim: i64, %release: i64, %depth: i32) -> (i64, i64, i32) {
    %zero = arith.constant 0 : i64
    %none = arith.constant 0 : i32
    %max = arith.constant 18446744073709551615 : i64
    %small = arith.subi %max, %claim : i64
    %no_claim = arith.cmpi eq, %claim, %zero : i64
    %no_release = arith.cmpi eq, %release, %zero : i64
    %neutral = arith.andi %no_claim, %no_release : i1
    %local = arith.select %neutral, %depth, %none : i32
    return %release, %small, %local : i64, i64, i32
  }

  // Bias the signed release-minus-claim delta to an unsigned sort key.
  func.func @release_key(%claim: i128, %release: i128) -> (i128, i128) {
    %bias = arith.constant 170141183460469231731687303715884105728 : i128
    %top = arith.addi %bias, %release : i128
    %key = arith.subi %top, %claim : i128
    return %key, %release : i128, i128
  }

  // Prefer a shorter GPU completion time and then a smaller allocation.
  // Among equally sized plans, prefer fewer verified command groups.
  // Cumulative live byte-nanoseconds break the final tie.
  func.func @prefer_order(%best_time: i64, %best_bytes: i64, %best_groups: i64,
                          %best_area: i128, %time: i64, %bytes: i64,
                          %groups: i64, %area: i128, %cap: i64) -> i1 {
    %valid = arith.cmpi ule, %bytes, %cap : i64
    %over = arith.cmpi ugt, %best_bytes, %cap : i64
    %faster = arith.cmpi ult, %time, %best_time : i64
    %tie = arith.cmpi eq, %time, %best_time : i64
    %smaller = arith.cmpi ult, %bytes, %best_bytes : i64
    %same = arith.cmpi eq, %bytes, %best_bytes : i64
    %lower = arith.cmpi ult, %area, %best_area : i128
    %merged = arith.cmpi ult, %groups, %best_groups : i64
    %sameGroups = arith.cmpi eq, %groups, %best_groups : i64
    %pressure = arith.andi %sameGroups, %lower : i1
    %simpler = arith.ori %merged, %pressure : i1
    %lighter = arith.andi %same, %simpler : i1
    %efficient = arith.ori %smaller, %lighter : i1
    %break = arith.andi %tie, %efficient : i1
    %better = arith.ori %faster, %break : i1
    %prefer = arith.ori %over, %better : i1
    %accept = arith.andi %valid, %prefer : i1
    return %accept : i1
  }

  // A candidate can win on its own kernel or on a whole-frame measurement.
  // Inputs are validated ns (at most 1 second) from six interleaved pairs.
  // A zero frame time means that only kernel timestamps were available.
  func.func @prefer_specialization(%local: i64, %next: i64,
                                  %frame: i64, %proposed: i64,
                                  %wins: i32, %frames: i32,
                                  %responsive: i1) -> i1 {
    %zero = arith.constant 0 : i64
    %two = arith.constant 2 : i64
    %floor = arith.constant 2000 : i64
    %five = arith.constant 5 : i32
    %six = arith.constant 6 : i32
    %strong = arith.constant 92 : i64
    %normal = arith.constant 95 : i64
    %small = arith.constant 98 : i64
    %scale = arith.constant 100 : i64
    %bound = arith.constant 110 : i64
    %cost = arith.muli %next, %scale : i64
    %normalCost = arith.muli %local, %normal : i64
    %smallCost = arith.muli %local, %small : i64
    %fast = arith.cmpi ule, %cost, %normalCost : i64
    %close = arith.cmpi ult, %cost, %smallCost : i64
    %consistent = arith.cmpi uge, %wins, %five : i32
    %unanimous = arith.cmpi eq, %wins, %six : i32
    %win = arith.andi %consistent, %fast : i1
    %tight = arith.andi %unanimous, %close : i1
    %narrow = arith.andi %responsive, %tight : i1
    %kernel = arith.ori %win, %narrow : i1

    // A local slowdown is allowed only with unanimous and substantial
    // end-to-end wins that pay at least twice its additional cost.
    %maximum = arith.muli %local, %bound : i64
    %bounded = arith.cmpi ule, %cost, %maximum : i64
    %total = arith.muli %proposed, %scale : i64
    %full = arith.muli %frame, %strong : i64
    %substantial = arith.cmpi ule, %total, %full : i64
    %all = arith.cmpi eq, %frames, %six : i32
    %extra = arith.maxui %next, %local : i64
    %delta = arith.subi %extra, %local : i64
    %twice = arith.muli %delta, %two : i64
    %margin = arith.maxui %twice, %floor : i64
    %required = arith.addi %proposed, %margin : i64
    %paid = arith.cmpi ule, %required, %frame : i64
    %worth = arith.andi %bounded, %paid : i1
    %always = arith.andi %all, %substantial : i1
    %trade = arith.andi %worth, %always : i1
    %cheaper = arith.cmpi ule, %next, %local : i64
    %acceptable = arith.ori %cheaper, %trade : i1
    %nonzero = arith.cmpi ne, %proposed, %zero : i64
    %enough = arith.cmpi uge, %frames, %five : i32
    %valid = arith.andi %nonzero, %enough : i1
    %limit = arith.muli %frame, %normal : i64
    %quicker = arith.cmpi ule, %total, %limit : i64
    %gain = arith.andi %quicker, %valid : i1
    %frameWin = arith.andi %acceptable, %gain : i1
    %adopt = arith.ori %kernel, %frameWin : i1
    return %adopt : i1
  }

  // Both the frame race and the learned physical order use this guard.
  // Each upper sample is the second largest in its window. A single slow
  // sample cannot veto a switch. These short windows do not estimate P95.
  func.func @reject_regression(%base: i64, %trial: i64, %upper: i64,
                               %trialUpper: i64, %losses: i32, %order: i1) -> i1 {
    %zero = arith.constant 0 : i64
    %two = arith.constant 2 : i32
    %four = arith.constant 4 : i32
    %framePct = arith.constant 3 : i64
    %orderPct = arith.constant 5 : i64
    %percent = arith.constant 100 : i64
    %eight = arith.constant 8 : i64
    %floor = arith.constant 2000 : i64
    %tailFloor = arith.constant 50000 : i64
    %pct = arith.select %order, %orderPct, %framePct : i64
    %product = arith.muli %base, %pct : i64
    %fraction = arith.divui %product, %percent : i64
    %delta = arith.maxui %fraction, %floor : i64
    %limit = arith.addi %base, %delta : i64
    %slow = arith.cmpi ugt, %trial, %limit : i64
    %often = arith.cmpi uge, %losses, %four : i32
    %medianBad = arith.andi %slow, %often : i1
    %tailFrac = arith.divui %upper, %eight : i64
    %margin = arith.maxui %tailFrac, %tailFloor : i64
    %ceiling = arith.addi %upper, %margin : i64
    %spike = arith.cmpi ugt, %trialUpper, %ceiling : i64
    %repeated = arith.cmpi uge, %losses, %two : i32
    %tailBad = arith.andi %spike, %repeated : i1
    %regression = arith.ori %medianBad, %tailBad : i1
    %measured = arith.cmpi ne, %base, %zero : i64
    %reject = arith.andi %measured, %regression : i1
    return %reject : i1
  }

  // CPU recording has an independent clock. The runtime caps this width
  // by the ready work and the available worker pool, and times real joins.
  func.func @recording_width(%work: i64, %serial: i64) -> i64 {
    %one = arith.constant 1 : i64
    %eight = arith.constant 8 : i64
    %grain = arith.constant 80000 : i64
    %cost = arith.maxui %work, %serial : i64
    %width = arith.divui %cost, %grain : i64
    %positive = arith.maxui %one, %width : i64
    %bounded = arith.minui %positive, %eight : i64
    return %bounded : i64
  }

  func.func @prefer_parallel(%serial: i64, %parallel: i64, %wins: i32) -> i1 {
    %three = arith.constant 3 : i32
    %threshold = arith.constant 95 : i64
    %scale = arith.constant 100 : i64
    %repeated = arith.cmpi uge, %wins, %three : i32
    %actual = arith.muli %parallel, %scale : i64
    %limit = arith.muli %serial, %threshold : i64
    %faster = arith.cmpi ult, %actual, %limit : i64
    %accept = arith.andi %repeated, %faster : i1
    return %accept : i1
  }

  // Compare whole submissions. Hidden work is the sum over disjoint
  // fork/join intervals. A tie must pay for every transfer, private slot
  // and queue crossing before it can replace a simpler plan.
  func.func @prefer_queue_plan(%prev: i64, %prev_transfer: i64,
                               %prev_private: i64, %prev_regions: i64, %prev_arena: i64,
                               %hidden: i64, %transfer: i64, %private: i64,
                               %regions: i64, %arena: i64, %limit: i64) -> i1 {
    %zero = arith.constant 0 : i64
    %fits = arith.cmpi ule, %private, %limit : i64
    %useful = arith.cmpi ugt, %hidden, %zero : i64
    %eligible = arith.andi %fits, %useful : i1
    %smaller = arith.cmpi ult, %arena, %prev_arena : i64
    %fewer = arith.cmpi ult, %regions, %prev_regions : i64
    %tie_regions = arith.cmpi eq, %regions, %prev_regions : i64
    %reduce = arith.select %tie_regions, %smaller, %fewer : i1
    %reuse = arith.cmpi ult, %private, %prev_private : i64
    %tie_private = arith.cmpi eq, %private, %prev_private : i64
    %budget = arith.select %tie_private, %reduce, %reuse : i1
    %lighter = arith.cmpi ult, %transfer, %prev_transfer : i64
    %tie_transfer = arith.cmpi eq, %transfer, %prev_transfer : i64
    %traffic = arith.select %tie_transfer, %budget, %lighter : i1
    %faster = arith.cmpi ugt, %hidden, %prev : i64
    %tie = arith.cmpi eq, %hidden, %prev : i64
    %prefer = arith.select %tie, %traffic, %faster : i1
    %accept = arith.andi %eligible, %prefer : i1
    return %accept : i1
  }

  // The reflected store is unconditional for every active 2D coordinate.
  // A rounded-up launch must also have a bounds guard on this destination.
  func.func @queue_covers_image(%x: i64, %y: i64, %width: i64, %height: i64, %guarded: i1) -> i1 {
    %full_x = arith.cmpi uge, %x, %width : i64
    %full_y = arith.cmpi uge, %y, %height : i64
    %full = arith.andi %full_x, %full_y : i1
    %exact_x = arith.cmpi eq, %x, %width : i64
    %exact_y = arith.cmpi eq, %y, %height : i64
    %exact = arith.andi %exact_x, %exact_y : i1
    %covered = arith.select %guarded, %full, %exact : i1
    return %covered : i1
  }

  // Each private image starts and ends in the primary handoff state.
  // Sampled and storage reads require distinct native layouts. A write
  // needs ordering even if both descriptors use the storage layout.
  func.func @queue_image_barrier(%producer_writes: i1, %consumer_writes: i1, %source_storage: i1, %target_storage: i1, %gap: i64) -> (i1, i1) {
    %zero = arith.constant 0 : i64
    %write = arith.ori %producer_writes, %consumer_writes : i1
    %change = arith.cmpi ne, %source_storage, %target_storage : i1
    %hazard = arith.ori %write, %change : i1
    %independent = arith.cmpi ugt, %gap, %zero : i64
    %split = arith.andi %change, %independent : i1
    return %hazard, %split : i1, i1
  }

  // A candidate performs a full lifetime and queue validation. Keep small
  // searches inline. Limit both live scheduling scratch and worker wakeups.
  func.func @queue_setup_width(%passes: i64, %candidates: i64) -> i64 {
    %one = arith.constant 1 : i64
    %cap = arith.constant 8 : i64
    %grain = arith.constant 192 : i64
    %max_ops = arith.constant 1536 : i64
    %max_trials = arith.constant 128 : i64
    %n = arith.minui %candidates, %max_trials : i64
    %m = arith.minui %passes, %max_ops : i64
    %work = arith.muli %n, %m : i64
    %groups = arith.divui %work, %grain : i64
    %ready = arith.minui %groups, %n : i64
    %bounded = arith.minui %ready, %cap : i64
    %width = arith.maxui %bounded, %one : i64
    return %width : i64
  }
}
