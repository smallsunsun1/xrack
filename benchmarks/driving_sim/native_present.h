#pragma once

#include <cstdint>
#include <memory>
#include <string>
#include <vector>

struct NativePresentation {
  std::uint64_t hostMicros;
  int width;
  int height;
  std::uint64_t sequence;
  std::uint64_t startedHostMicros;
};

struct NativePresentationState;

/// Observe the drawables of one Cocoa view without controlling presentation.
class NativePresentationObserver {
public:
  explicit NativePresentationObserver(void *nativeView);
  NativePresentationObserver(const NativePresentationObserver &) = delete;
  NativePresentationObserver &operator=(const NativePresentationObserver &) =
      delete;

  std::vector<NativePresentation> samples() const;
  void setAdapterName(std::string name);
  std::string adapterName() const;
  void beginUpdate(std::uint64_t sequence);
  void beginFrame();
  void synchronizeFrame();
  void endFrame();

private:
  std::shared_ptr<NativePresentationState> m_state;
};
