cmake_minimum_required(VERSION 3.24)
project(xrack_qt_canvas_benchmark LANGUAGES CXX)

find_package(Qt6 6.8 REQUIRED COMPONENTS Gui Quick)

if(APPLE AND TARGET WrapOpenGL::WrapOpenGL)
    get_target_property(opengl_libraries WrapOpenGL::WrapOpenGL INTERFACE_LINK_LIBRARIES)
    list(FILTER opengl_libraries EXCLUDE REGEX "AGL(\\.framework)?$")
    set_property(TARGET WrapOpenGL::WrapOpenGL PROPERTY INTERFACE_LINK_LIBRARIES "${opengl_libraries}")
endif()

add_executable(qt_canvas_benchmark qt.cpp)
target_compile_features(qt_canvas_benchmark PRIVATE cxx_std_20)
target_link_libraries(qt_canvas_benchmark PRIVATE Qt6::GuiPrivate Qt6::Quick)
