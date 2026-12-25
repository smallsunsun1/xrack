cmake_minimum_required(VERSION 3.24)
project(pilot_qt_benchmark LANGUAGES CXX)

find_package(Qt6 6.8 REQUIRED COMPONENTS Gui Quick Quick3D)

# Qt 6.8 advertises the legacy AGL framework through GuiPrivate. Modern
# macOS SDKs omit AGL, and the benchmark only uses Metal.
if(APPLE AND TARGET WrapOpenGL::WrapOpenGL)
    get_target_property(opengl_libraries WrapOpenGL::WrapOpenGL INTERFACE_LINK_LIBRARIES)
    list(FILTER opengl_libraries EXCLUDE REGEX "AGL(\\.framework)?$")
    set_property(TARGET WrapOpenGL::WrapOpenGL PROPERTY INTERFACE_LINK_LIBRARIES "${opengl_libraries}")
endif()

add_executable(pilot_qt_benchmark main.cpp)
target_compile_features(pilot_qt_benchmark PRIVATE cxx_std_20)
target_link_libraries(pilot_qt_benchmark PRIVATE Qt6::GuiPrivate Qt6::Quick Qt6::Quick3D)

if(APPLE)
    enable_language(OBJCXX)
    target_sources(pilot_qt_benchmark PRIVATE native_present.mm)
    set_property(TARGET pilot_qt_benchmark PROPERTY OBJCXX_STANDARD 20)
    set_property(TARGET pilot_qt_benchmark PROPERTY OBJCXX_STANDARD_REQUIRED ON)
    find_library(PILOT_APPKIT AppKit REQUIRED)
    find_library(PILOT_METAL Metal REQUIRED)
    find_library(PILOT_QUARTZCORE QuartzCore REQUIRED)
    target_link_libraries(pilot_qt_benchmark PRIVATE ${PILOT_APPKIT} ${PILOT_METAL} ${PILOT_QUARTZCORE})
endif()
