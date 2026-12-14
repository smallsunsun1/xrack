#include "canvas_probe.hpp"

#include <cstdlib>
#include <iostream>
#include <stdexcept>
#include <string_view>

int main(int argc, char** argv) {
    if (argc != 2 && (argc != 3 || std::string_view(argv[2]) != "--check")) {
        std::cerr << "Usage: canvas_consumer CANVAS_PROBE.mlir [--check]\n";
        return EXIT_FAILURE;
    }

    try {
        canvas_demo::CanvasProbe ui(argv[1]);
        if (ui.get_command_width().pixels != 128.0) {
            throw std::runtime_error("The SDK's Canvas2D rectangle returned an unexpected width");
        }
        if (argc == 2) {
            ui.run();
        }
    } catch (const std::exception& error) {
        std::cerr << error.what() << '\n';
        return EXIT_FAILURE;
    }
}
