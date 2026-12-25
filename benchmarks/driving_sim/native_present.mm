#include "native_present.h"

#import <AppKit/AppKit.h>
#import <Metal/Metal.h>
#import <QuartzCore/CAMetalLayer.h>
#import <objc/runtime.h>

#include <cmath>
#include <mutex>
#include <stdexcept>
#include <utility>

struct NativeFrameStamp {
  std::uint64_t sequence = 0;
  std::uint64_t startedHostMicros = 0;
};

struct NativePresentationState {
  CAMetalLayer *layer = nil;
  std::mutex mutex;
  std::vector<NativePresentation> samples;
  std::string adapterName;
  NativeFrameStamp latestUpdate;
  std::shared_ptr<NativeFrameStamp> frame;
};

namespace {

std::mutex observerMutex;
std::weak_ptr<NativePresentationState> activeObserver;
using NextDrawable = id<CAMetalDrawable> (*)(CAMetalLayer *, SEL);
NextDrawable originalNextDrawable = nullptr;

id<CAMetalDrawable> observeDrawable(CAMetalLayer *layer, SEL selector) {
  id<CAMetalDrawable> drawable = originalNextDrawable(layer, selector);
  if (!drawable)
    return drawable;

  std::shared_ptr<NativePresentationState> state;
  {
    std::lock_guard lock(observerMutex);
    state = activeObserver.lock();
  }
  if (!state || state->layer != layer)
    return drawable;

  const int width = static_cast<int>(drawable.texture.width);
  const int height = static_cast<int>(drawable.texture.height);
  std::shared_ptr<NativeFrameStamp> frame;
  {
    std::lock_guard lock(state->mutex);
    frame = state->frame;
  }
  [drawable addPresentedHandler:^(id<MTLDrawable> displayed) {
    const CFTimeInterval time = displayed.presentedTime;
    if (!(time > 0.0) || !std::isfinite(time))
      return;
    std::lock_guard lock(state->mutex);
    // The drawable can be acquired before QML sync. Its own frame receives
    // the stamp during sync and retains it through the completion callback.
    const auto stamp = frame ? *frame : NativeFrameStamp{};
    state->samples.push_back({static_cast<std::uint64_t>(time * 1'000'000.0),
                              width, height, stamp.sequence,
                              stamp.startedHostMicros});
  }];
  return drawable;
}

} // namespace

NativePresentationObserver::NativePresentationObserver(void *nativeView)
    : m_state(std::make_shared<NativePresentationState>()) {
  auto *view = static_cast<NSView *>(nativeView);
  CALayer *backing = view.layer;
  if (![backing isKindOfClass:CAMetalLayer.class])
    throw std::runtime_error("Qt Quick window has no Metal backing layer");
  m_state->layer = static_cast<CAMetalLayer *>(backing);

  std::lock_guard lock(observerMutex);
  if (!activeObserver.expired())
    throw std::runtime_error("Only one native benchmark window is supported");
  if (!originalNextDrawable) {
    // This executable has one benchmark window. Observe its layer only and
    // return the original drawable to Qt's render loop.
    Method method = class_getInstanceMethod(CAMetalLayer.class, @selector(nextDrawable));
    if (!method)
      throw std::runtime_error("Metal does not expose nextDrawable");
    originalNextDrawable =
        reinterpret_cast<NextDrawable>(method_getImplementation(method));
    method_setImplementation(method, reinterpret_cast<IMP>(observeDrawable));
  }
  activeObserver = m_state;
}

std::vector<NativePresentation> NativePresentationObserver::samples() const {
  std::lock_guard lock(m_state->mutex);
  return m_state->samples;
}

void NativePresentationObserver::setAdapterName(std::string name) {
  std::lock_guard lock(m_state->mutex);
  m_state->adapterName = std::move(name);
}

std::string NativePresentationObserver::adapterName() const {
  std::lock_guard lock(m_state->mutex);
  return m_state->adapterName;
}

void NativePresentationObserver::beginUpdate(std::uint64_t sequence) {
  const auto started = static_cast<std::uint64_t>(CACurrentMediaTime() * 1'000'000.0);
  std::lock_guard lock(m_state->mutex);
  m_state->latestUpdate = {sequence, started};
}

void NativePresentationObserver::beginFrame() {
  std::lock_guard lock(m_state->mutex);
  m_state->frame = std::make_shared<NativeFrameStamp>();
}

void NativePresentationObserver::synchronizeFrame() {
  std::lock_guard lock(m_state->mutex);
  if (m_state->frame)
    *m_state->frame = m_state->latestUpdate;
}

void NativePresentationObserver::endFrame() {
  std::lock_guard lock(m_state->mutex);
  m_state->frame.reset();
}
