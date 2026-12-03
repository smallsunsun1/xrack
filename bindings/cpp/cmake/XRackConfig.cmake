get_filename_component(_xrack_prefix "${CMAKE_CURRENT_LIST_DIR}/../../.." ABSOLUTE)

if(NOT APPLE)
    set(XRack_FOUND FALSE)
    set(XRack_NOT_FOUND_MESSAGE "This XRack SDK targets macOS ARM64.")
    return()
endif()

if(NOT TARGET XRack::XRack)
    add_library(XRack::XRack SHARED IMPORTED)
    set_target_properties(XRack::XRack PROPERTIES
        IMPORTED_LOCATION "${_xrack_prefix}/lib/libxrack_cpp.dylib"
        INTERFACE_INCLUDE_DIRECTORIES "${_xrack_prefix}/include"
        INTERFACE_COMPILE_FEATURES cxx_std_20
    )

    add_executable(XRack::Compiler IMPORTED)
    set_target_properties(XRack::Compiler PROPERTIES
        IMPORTED_LOCATION "${_xrack_prefix}/bin/xrackc"
        XRACK_CPP_GENERATOR "${_xrack_prefix}/share/xrack/generate.py"
    )
endif()

function(xrack_target_sources target visibility source)
    cmake_parse_arguments(PARSE_ARGV 3 UI "" "NAMESPACE" "DEPENDS")
    if(UI_UNPARSED_ARGUMENTS OR UI_KEYWORDS_MISSING_VALUES)
        message(FATAL_ERROR "xrack_target_sources expects NAMESPACE and DEPENDS options")
    endif()
    if(NOT UI_NAMESPACE)
        set(UI_NAMESPACE xrack_ui)
    endif()

    find_package(Python3 3.10 REQUIRED COMPONENTS Interpreter)
    get_target_property(generator XRack::Compiler XRACK_CPP_GENERATOR)
    get_filename_component(input "${source}" ABSOLUTE BASE_DIR "${CMAKE_CURRENT_SOURCE_DIR}")
    get_filename_component(stem "${input}" NAME_WE)
    set(directory "${CMAKE_CURRENT_BINARY_DIR}/xrack/${target}")
    set(interface "${directory}/${stem}.json")
    set(module "${directory}/${stem}.mlir")
    set(header "${directory}/${stem}.hpp")

    add_custom_command(
        OUTPUT "${header}" "${module}" "${interface}"
        COMMAND "${CMAKE_COMMAND}" -E make_directory "${directory}"
        COMMAND XRack::Compiler --emit interface "${input}" -o "${interface}"
        COMMAND XRack::Compiler --emit mlir "${input}" -o "${module}"
        COMMAND Python3::Interpreter "${generator}" "${interface}" -o "${header}" --namespace "${UI_NAMESPACE}"
        DEPENDS "${input}" ${UI_DEPENDS} XRack::Compiler "${generator}"
        WORKING_DIRECTORY "${CMAKE_CURRENT_SOURCE_DIR}"
        VERBATIM
    )

    target_sources(${target} ${visibility} "${header}")
    target_include_directories(${target} ${visibility} "${directory}")
    set_property(TARGET ${target} APPEND PROPERTY XRACK_MLIR_FILES "${module}")
endfunction()

unset(_xrack_prefix)
