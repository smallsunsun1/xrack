// Experimental Metal submission for traffic_bench. The pipeline, material
// bindings, visibility lists and validated indirect arguments belong to wgpu.
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>

#include <atomic>
#include <cstdio>
#include <mutex>
#include <vector>

namespace {
constexpr char source[] = R"msl(
#include <metal_stdlib>
using namespace metal;

struct Draw {
    uint indexCount, instanceCount, firstIndex;
    int baseVertex;
    uint firstInstance;
};
struct Output { command_buffer commands [[id(0)]]; };

template <typename Index>
kernel void emit(const device Draw *args [[buffer(0)]],
                 const device Index *indices [[buffer(1)]],
                 device Output &out [[buffer(2)]],
                 uint slot [[thread_position_in_grid]]) {
    render_command command(out.commands, slot);
    command.reset();
    Draw draw = args[slot];
    if (draw.indexCount && draw.instanceCount) {
        command.draw_indexed_primitives(primitive_type::triangle,
            draw.indexCount, indices + draw.firstIndex, draw.instanceCount,
            draw.baseVertex, draw.firstInstance);
    }
}
template [[host_name("emit16")]] kernel void emit<ushort>(
    const device Draw *, const device ushort *, device Output &, uint);
template [[host_name("emit32")]] kernel void emit<uint>(
    const device Draw *, const device uint *, device Output &, uint);
)msl";

struct Slot {
  id<MTLIndirectCommandBuffer> commands;
  id<MTLBuffer> output;
};
struct Pipeline {
  std::mutex lock;
  std::vector<Slot> spare;

  Slot acquire(uint32_t count) {
    {
      std::lock_guard<std::mutex> guard(lock);
      for (auto iter = spare.begin(); iter != spare.end(); ++iter) {
        if (iter->commands.size == count) {
          Slot result = *iter;
          spare.erase(iter);
          return result;
        }
      }
    }
    auto descriptor = [MTLIndirectCommandBufferDescriptor new];
    descriptor.commandTypes = MTLIndirectCommandTypeDrawIndexed;
    descriptor.inheritPipelineState = YES;
    descriptor.inheritBuffers = YES;
    id<MTLDevice> device = state.device;
    id<MTLIndirectCommandBuffer> commands =
        [device newIndirectCommandBufferWithDescriptor:descriptor
                                       maxCommandCount:count
                                               options:MTLResourceStorageModePrivate];
    id<MTLArgumentEncoder> writer = [function newArgumentEncoderWithBufferIndex:2];
    if (!commands || !writer)
      return {};
    id<MTLBuffer> output = [device newBufferWithLength:writer.encodedLength
                                               options:MTLResourceStorageModeShared];
    if (!output)
      return {};
    [writer setArgumentBuffer:output offset:0];
    [writer setIndirectCommandBuffer:commands atIndex:0];
    return {commands, output};
  }

  void recycle(Slot slot) {
    std::lock_guard<std::mutex> guard(lock);
    if (spare.size() < 64)
      spare.push_back(slot);
  }

  id<MTLComputePipelineState> state;
  id<MTLFunction> function;
  Pipeline(id<MTLDevice> device, NSString *name) {
    NSError *error = nil;
    id<MTLLibrary> library = [device newLibraryWithSource:@(source) options:nil error:&error];
    function = [library newFunctionWithName:name];
    if (function) {
      state = [device newComputePipelineStateWithFunction:function error:&error];
    }
    if (!state) {
      NSLog(@"XRack Metal indirect pipeline unavailable: %@", error);
    }
  }
};

std::atomic<unsigned long> batches{0}, draws{0}, failures{0};
struct Report {
  ~Report() {
    std::fprintf(stderr, "metal_icb_batches=%lu metal_icb_draws=%lu metal_icb_errors=%lu\n",
                 batches.load(), draws.load(), failures.load());
  }
};
} // namespace

extern "C" bool traffic_icb_encode(id<MTLComputeCommandEncoder> compute,
                                   id<MTLCommandBuffer> render, id<MTLRenderCommandEncoder> pass,
                                   id<MTLBuffer> indices, uint64_t start, uint64_t stride,
                                   id<MTLBuffer> arguments, uint64_t offset, uint32_t count) {
  @autoreleasepool {
    static Report report;
    id<MTLDevice> device = compute.device;
    if (![device supportsFamily:MTLGPUFamilyApple7] || start % 4 || offset % 4 ||
        (stride != 2 && stride != 4) || offset + count * 20ull > arguments.length) {
      return false;
    }
    static Pipeline p16(device, @"emit16"), p32(device, @"emit32");
    Pipeline &pipeline = stride == 2 ? p16 : p32;
    if (!pipeline.state || pipeline.state.device != device) {
      return false;
    }
    Slot slot = pipeline.acquire(count);
    if (!slot.commands)
      return false;
    [compute setComputePipelineState:pipeline.state];
    [compute setBuffer:arguments offset:offset atIndex:0];
    [compute setBuffer:indices offset:start atIndex:1];
    [compute setBuffer:slot.output offset:0 atIndex:2];
    [compute useResource:slot.commands usage:MTLResourceUsageWrite];
    [compute dispatchThreads:MTLSizeMake(count, 1, 1)
        threadsPerThreadgroup:MTLSizeMake(count, 1, 1)];
    [pass useResource:indices usage:MTLResourceUsageRead stages:MTLRenderStageVertex];
    [pass executeCommandsInBuffer:slot.commands withRange:NSMakeRange(0, count)];
    // wgpu can use unretained render command buffers. Keep the ICB alive
    // until completion, including failed or superseded frames.
    [render addCompletedHandler:^(id<MTLCommandBuffer> buffer) {
      pipeline.recycle(slot);
      if (buffer.status == MTLCommandBufferStatusError) {
        failures++;
      } else {
        batches++;
        draws += count;
      }
    }];
    return true;
  }
}
