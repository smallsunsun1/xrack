"""Generate C++20 types and interpreter wrappers from an XRack interface."""

from __future__ import annotations

import argparse
import json
import re
from pathlib import Path
from typing import Any

# Begin generated host types from bindings/host/types.json
INTERFACE_VERSION = 1
SCALARS = {
    "point2d": "xrack::Point2D",
    "point3d": "xrack::Point3D",
    "bool": "bool",
    "int": "int64_t",
    "float": "double",
    "string": "std::string",
    "Date": "xrack::Date",
    "Time": "xrack::Time",
    "ColorScheme": "xrack::ColorScheme",
    "length": "xrack::Length",
    "color": "xrack::Color",
}
MODEL_ELEMENTS = {"int", "string", "Date"}


def host_members(
    components: dict[str, Any], root: str, group: str
) -> list[tuple[str, str, dict[str, Any]]]:
    """Return the wrapper name, qualified runtime key and declaration."""
    result = []
    for owner, component in components.items():
        if owner != root and not component["global"]:
            continue
        prefix = owner[:1].lower() + owner[1:] + "-" if component["global"] else ""
        for key, declaration in component.get(group, {}).items():
            wire = f"{owner}.{key}" if component["global"] else key
            result.append((prefix + key, wire, declaration))
    return result

# End generated host types
KEYWORDS = set(
    "alignas alignof asm auto bool break case catch char char8_t char16_t char32_t "
    "class concept const consteval constexpr constinit const_cast continue co_await "
    "co_return co_yield decltype default delete do double dynamic_cast else enum explicit "
    "export extern false float for friend goto if inline int long mutable namespace new "
    "noexcept nullptr operator private protected public register reinterpret_cast requires "
    "return short signed sizeof static static_assert static_cast struct switch template "
    "this thread_local throw true try typedef typeid typename union unsigned using "
    "virtual void volatile wchar_t while and and_eq bitand bitor compl not not_eq or "
    "or_eq xor xor_eq import module".split()
)


def name(raw: str) -> str:
    result = raw.replace("-", "_")
    if re.fullmatch(r"_[0-9]+", result):
        return "value" + result[1:]
    if not re.fullmatch(r"[A-Za-z][A-Za-z0-9_]*", result) or "__" in result:
        raise ValueError(f"unsupported C++ identifier {raw!r}")
    return result + "_" if result in KEYWORDS else result


def check_names(names: list[str]) -> None:
    if len(set(names)) != len(names):
        raise ValueError(f"duplicate generated C++ names in {names}")


def q(text: str) -> str:
    return json.dumps(text)


class Generator:
    def __init__(self, schema: dict[str, Any], namespace: str) -> None:
        if schema.get("version") != INTERFACE_VERSION:
            raise ValueError("unsupported XRack host interface version")
        self.schema = schema
        self.records: dict[str, Any] = schema["records"]
        self.namespace = name(namespace)

    def type(self, raw: str, qualified: bool = False) -> str:
        if raw in SCALARS:
            return SCALARS[raw]
        if raw.startswith("[") and raw.endswith("]"):
            element = raw[1:-1]
            if element in MODEL_ELEMENTS or element in self.records:
                return f"std::vector<{self.type(element, qualified)}>"
        if raw in self.records:
            return f"{self.namespace}::{name(raw)}" if qualified else name(raw)
        raise ValueError(f"C++ binding has no codec for XRack type {raw!r}")

    def ordered_records(self) -> list[str]:
        active: set[str] = set()
        ordered: list[str] = []

        def visit(raw: str) -> None:
            if raw in active:
                raise ValueError(f"recursive C++ record {raw!r}")
            if raw in ordered or raw not in self.records:
                return
            active.add(raw)
            record = self.records[raw]
            groups = [
                record["fields"],
                *(variant["fields"] for variant in record["variants"]),
            ]
            for fields in groups:
                for field in fields:
                    visit(field["ty"].strip("[]"))
            ordered.append(raw)
            active.remove(raw)

        for key in self.records:
            visit(key)
        return ordered

    def fields(self, fields: list[dict[str, str]]) -> list[str]:
        check_names([name(field["name"]) for field in fields])
        return [
            f"    {self.type(field['ty'])} {name(field['name'])}{{}};"
            for field in fields
        ]

    def record_type(self, raw: str) -> list[str]:
        record = self.records[raw]
        variants = record["variants"]
        short = name(raw)
        if not variants:
            return [f"struct {short} {{", *self.fields(record["fields"]), "};"]
        variant_names = [name(v["name"]) for v in variants]
        check_names(variant_names)
        lines = [f"namespace {short}Variants {{"]
        for variant in variants:
            lines.extend(
                [
                    f"struct {name(variant['name'])} {{",
                    *self.fields(variant["fields"]),
                    "};",
                ]
            )
        lines.append("}")
        args = ", ".join(f"{short}Variants::{variant}" for variant in variant_names)
        lines.append(f"using {short} = std::variant<{args}>;")
        return lines

    def encode(
        self, raw: str, fields: list[dict[str, str]], item: str, tag: int | None
    ) -> str:
        names = [q(field["name"]) for field in fields]
        values = [
            f"Codec<{self.type(field['ty'], True)}>::encode({item}.{name(field['name'])})"
            for field in fields
        ]
        if tag is not None:
            names.insert(0, '"discriminant"')
            values.insert(0, f"Codec<int64_t>::encode({tag})")
        return f"record({q(raw)}, {{{', '.join(names)}}}, {{{', '.join(values)}}})"

    def decode(self, fields: list[dict[str, str]]) -> str:
        return ", ".join(
            f"field<{self.type(item['ty'], True)}>(value, {q(item['name'])})"
            for item in fields
        )

    def codec(self, raw: str) -> list[str]:
        ty = self.type(raw, True)
        record = self.records[raw]
        variants = record["variants"]
        fields = record["fields"]
        lines = [
            f"template<> struct Codec<{ty}> {{",
            f"    static constexpr std::string_view type_name = {q(raw)};",
            f"    static Value encode(const {ty}& value) {{",
        ]
        if not variants:
            if not fields:
                lines.append("        (void)value;")
            lines.append(f"        return {self.encode(raw, fields, 'value', None)};")
        else:
            lines.append("        switch (value.index()) {")
            for i, v in enumerate(variants):
                lines.append(
                    f"        case {i}: return {self.encode(raw, v['fields'], f'std::get<{i}>(value)', i)};"
                )
            lines.extend(
                [
                    '        default: throw std::runtime_error("invalid C++ variant");',
                    "        }",
                ]
            )
        lines.extend(
            [
                "    }",
                f"    static {ty} decode(BorrowedValue value) {{",
                "        detail::check_collection(value, type_name);",
            ]
        )
        if not variants:
            if not fields:
                lines.append("        (void)value;")
            lines.append(f"        return {{{self.decode(fields)}}};")
        else:
            lines.append('        switch (field<int64_t>(value, "discriminant")) {')
            for i, v in enumerate(variants):
                payload = f"{ty}Variants::{name(v['name'])}"
                lines.append(
                    f"        case {i}: return {payload}{{{self.decode(v['fields'])}}};"
                )
            lines.extend(
                [
                    '        default: throw std::runtime_error("invalid XRack variant");',
                    "        }",
                ]
            )
        return [*lines, "    }", "};"]

    def component(self, raw: str) -> list[str]:
        wrapper = name(raw)
        components = self.schema["components"]
        lines = [
            f"class {wrapper} {{",
            "public:",
            f"    explicit {wrapper}(std::string_view path) : component_(path, {q(raw)}, interface_json) {{}}",
            "    void run() { component_.run(); }",
            "    xrack::EmbeddedView embed(uint32_t width, uint32_t height, float scale = 1) {",
            "        return xrack::EmbeddedView(component_, width, height, scale);",
            "    }",
        ]
        names = [wrapper, "run", "embed", "component_"]
        for alias, prop, spec in host_members(components, raw, "properties"):
            ty = self.type(spec["type"])
            getter = f"get_{name(alias)}"
            names.append(getter)
            lines.append(
                f"    {ty} {getter}() const {{ return component_.get<{ty}>({q(prop)}); }}"
            )
            raw_type = spec["type"]
            if raw_type.startswith("[") and raw_type[1:-1] in self.records:
                row = self.type(raw_type[1:-1])
                writable = "true" if spec["writable"] else "false"
                model = f"model_{name(alias)}"
                names.append(model)
                lines.extend(
                    [
                        f"    xrack::RecordModel<{row}, {writable}> {model}() const {{",
                        f"        return component_.record_model<{row}, {writable}>({q(prop)});",
                        "    }",
                    ]
                )
            if spec["writable"]:
                setter = f"set_{name(alias)}"
                names.append(setter)
                lines.append(
                    f"    void {setter}(const {ty}& value) {{ component_.set({q(prop)}, value); }}"
                )
        for alias, callback, spec in host_members(components, raw, "callbacks"):
            base = name(alias)
            args = [self.type(item["ty"]) for item in spec["parameters"]]
            result = "void" if spec["result"] is None else self.type(spec["result"])
            signature = ", ".join(args)
            signature_args = "".join(f", {arg}" for arg in args)
            params = ", ".join(f"const {arg}& arg{i}" for i, arg in enumerate(args))
            values = "".join(f", arg{i}" for i in range(len(args)))
            names.append(f"invoke_{base}")
            lines.extend(
                [
                    f"    {result} invoke_{base}({params}) {{",
                    f"        return component_.invoke<{result}>({q(callback)}{values});",
                    "    }",
                ]
            )
            if spec.get("method"):
                continue
            names.append(f"on_{base}")
            lines.extend(
                [
                    f"    void on_{base}(std::function<{result}({signature})> fn) {{",
                    f"        component_.on<{result}{signature_args}>({q(callback)}, std::move(fn));",
                    "    }",
                ]
            )
            if result == "void" and not spec["pure"]:
                names.append(f"on_{base}_async")
                lines.extend(
                    [
                        f"    void on_{base}_async(std::function<xrack::Task({signature})> fn) {{",
                        f"        component_.on_async<{signature}>({q(callback)}, std::move(fn));",
                        "    }",
                    ]
                )
        for alias, signal, spec in host_members(components, raw, "signals"):
            method = f"connect_{name(alias)}"
            names.append(method)
            args = ", ".join(self.type(item["ty"]) for item in spec["parameters"])
            lines.extend(
                [
                    f"    [[nodiscard]] xrack::Connection {method}(std::function<void({args})> fn) {{",
                    f"        return component_.connect<{args}>({q(signal)}, std::move(fn));",
                    "    }",
                ]
            )
        check_names(names)
        return [*lines, "private:", "    xrack::Component component_;", "};"]

    def generate(self) -> str:
        ns = self.namespace
        records = self.ordered_records()
        components = {
            k: v for k, v in self.schema["components"].items() if not v["global"]
        }
        check_names(
            [
                "interface_json",
                *(name(key) for key in records),
                *(
                    f"{name(key)}Variants"
                    for key in records
                    if self.records[key]["variants"]
                ),
                *(name(key) for key in components),
            ]
        )
        interface = json.dumps(self.schema, ensure_ascii=False, separators=(",", ":"))
        lines = [
            "// Generated from an XRack host interface.",
            "#pragma once",
            "#include <xrack/host.hpp>",
            "#include <variant>",
            f"namespace {ns} {{",
            f'inline constexpr std::string_view interface_json = R"XRACK({interface})XRACK";',
        ]
        for raw in records:
            lines.extend(self.record_type(raw))
        lines.extend(["}", "namespace xrack {"])
        for raw in records:
            lines.extend(self.codec(raw))
        lines.extend(["}", f"namespace {ns} {{"])
        for raw in components:
            lines.extend(self.component(raw))
        return "\n".join([*lines, "}", ""])


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("schema", type=Path)
    parser.add_argument("-o", "--output", type=Path, required=True)
    parser.add_argument("--namespace", default="xrack_ui")
    args = parser.parse_args()
    schema = json.loads(args.schema.read_text(encoding="utf-8"))
    args.output.write_text(
        Generator(schema, args.namespace).generate(), encoding="utf-8"
    )


if __name__ == "__main__":
    main()
