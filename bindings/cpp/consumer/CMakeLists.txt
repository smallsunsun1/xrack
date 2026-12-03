cmake_minimum_required(VERSION 3.20)
project(XRackSdkConsumer LANGUAGES CXX)

find_package(XRack CONFIG REQUIRED)
add_executable(sdk_consumer main.cpp)
target_link_libraries(sdk_consumer PRIVATE XRack::XRack)
xrack_target_sources(sdk_consumer PRIVATE host_probe.xr NAMESPACE probe)
get_target_property(ui_module sdk_consumer XRACK_MLIR_FILES)

enable_testing()
add_test(NAME xrack_sdk_consumer COMMAND sdk_consumer "${ui_module}")
