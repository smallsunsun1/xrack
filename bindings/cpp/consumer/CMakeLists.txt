cmake_minimum_required(VERSION 3.20)
project(XRackSdkConsumer LANGUAGES CXX)

find_package(XRack CONFIG REQUIRED)

enable_testing()

function(add_sdk_consumer target cpp_file ui_file namespace)
    add_executable(${target} "${cpp_file}")
    target_link_libraries(${target} PRIVATE XRack::XRack)
    xrack_target_sources(${target} PRIVATE "${ui_file}" NAMESPACE "${namespace}")
    if(WIN32)
        set_target_properties(${target} PROPERTIES
            RUNTIME_OUTPUT_DIRECTORY "${CMAKE_CURRENT_BINARY_DIR}/${target}"
        )
        add_custom_command(TARGET ${target} POST_BUILD
            COMMAND "${CMAKE_COMMAND}" -E copy_if_different
                "$<TARGET_FILE:XRack::XRack>" "$<TARGET_FILE_DIR:${target}>"
            VERBATIM
        )
    endif()
endfunction()

add_sdk_consumer(sdk_consumer main.cpp host_probe.xr probe)
get_target_property(ui_module sdk_consumer XRACK_MLIR_FILES)
add_test(NAME xrack_sdk_consumer COMMAND sdk_consumer "${ui_module}")
add_custom_target(check_sdk_window
    COMMAND sdk_consumer "${ui_module}" --window
    DEPENDS sdk_consumer
    USES_TERMINAL VERBATIM
)

add_sdk_consumer(canvas_consumer canvas.cpp canvas_probe.xr canvas_demo)
get_target_property(canvas_module canvas_consumer XRACK_MLIR_FILES)
add_test(NAME xrack_sdk_canvas COMMAND canvas_consumer "${canvas_module}" --check)
add_custom_target(run_canvas
    COMMAND canvas_consumer "${canvas_module}"
    DEPENDS canvas_consumer
    USES_TERMINAL VERBATIM
)

if(APPLE)
    enable_language(OBJCXX)
    find_library(APPKIT AppKit REQUIRED)
    add_sdk_consumer(embedded_macos embedded_macos.mm host_probe.xr probe)
    # Use the C++ linker rule so the executable gets the SDK library's build RPATH.
    set_target_properties(embedded_macos PROPERTIES
        LINKER_LANGUAGE CXX
        OBJCXX_STANDARD 20
        OBJCXX_STANDARD_REQUIRED YES
    )
    target_compile_options(embedded_macos PRIVATE -fobjc-arc)
    target_link_libraries(embedded_macos PRIVATE "${APPKIT}")
    get_target_property(embedded_module embedded_macos XRACK_MLIR_FILES)
    add_custom_target(run_embedded
        COMMAND embedded_macos "${embedded_module}"
        DEPENDS embedded_macos
        USES_TERMINAL VERBATIM
    )
    add_custom_target(check_sdk_embedded
        COMMAND embedded_macos "${embedded_module}" --check
        DEPENDS embedded_macos
        USES_TERMINAL VERBATIM
    )
endif()
