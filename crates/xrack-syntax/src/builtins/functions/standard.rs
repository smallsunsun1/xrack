//! Math, strings, models, colors, dates, localization and logging.
use super::*;

const LOG_MESSAGE: &[Parameter] = &[Parameter::with_type(
    "message: string",
    &crate::ast::Type::String,
)];

const fn log_at(member: &'static str, documentation: &'static str) -> Function {
    Function {
        namespace: "Log",
        member,
        kind: FunctionKind::LogAt(member),
        parameters: LOG_MESSAGE,
        result: None,
        documentation,
    }
}

const fn math(
    kind: MathFunction,
    labels: &'static [Parameter],
    result: &'static str,
    docs: &'static str,
) -> Function {
    Function {
        namespace: "Math",
        member: kind.name(),
        kind: FunctionKind::Math(kind),
        parameters: labels,
        result: Some(result),
        documentation: docs,
    }
}

const DATE: Parameter = Parameter::with_type("date: Date", &Type::Date);
const DATE_FALLBACK: Parameter = Parameter::with_type("fallback: Date", &Type::Date);
const TEXT: Parameter = Parameter::with_type("text: string", &Type::String);
const NUMBER: Parameter = Parameter::with_type("value: float", &Type::Float);
const MODEL: Parameter = Parameter::new("model: [int] | [string] | [Date] | [Record] | [hit3d]");
const WRITABLE_MODEL: Parameter = Parameter::new("model: writable [Row]");
const MODEL_ROW: Parameter = Parameter::new("value: Row");
const MODEL_INDEX: Parameter = Parameter::with_type("index: int", &Type::Int);

const fn model_edit(
    edit: ModelEditKind,
    parameters: &'static [Parameter],
    documentation: &'static str,
) -> Function {
    Function {
        namespace: "Model",
        member: edit.name(),
        kind: FunctionKind::ModelEdit(edit),
        parameters,
        result: None,
        documentation,
    }
}
const OPACITY: Parameter = Parameter::with_type("alpha: float", &Type::Float);
const RGB: &[Parameter] = &[
    Parameter::with_type("red: int", &Type::Int),
    Parameter::with_type("green: int", &Type::Int),
    Parameter::with_type("blue: int", &Type::Int),
];
const RGBA: &[Parameter] = &[RGB[0], RGB[1], RGB[2], OPACITY];
const COLOR: Parameter = Parameter::with_type("color: color", &Type::Color);

const fn color(
    kind: ColorFunction,
    parameters: &'static [Parameter],
    docs: &'static str,
) -> Function {
    Function {
        namespace: "Colors",
        member: kind.name(),
        kind: FunctionKind::Color(kind),
        parameters,
        result: Some("color"),
        documentation: docs,
    }
}

const fn string(
    kind: StringFunction,
    parameters: &'static [Parameter],
    result: &'static str,
    docs: &'static str,
) -> Function {
    Function {
        namespace: "Strings",
        member: kind.name(),
        kind: FunctionKind::String(kind),
        parameters,
        result: Some(result),
        documentation: docs,
    }
}

pub(super) const TABLE: &[Function] = &[
    math(
        MathFunction::Min,
        &[Parameter::new("left: T"), Parameter::new("right: T")],
        "T",
        "Returns the smaller value. T can be int, float, length or percent. Int and float may be mixed.",
    ),
    math(
        MathFunction::Max,
        &[Parameter::new("left: T"), Parameter::new("right: T")],
        "T",
        "Returns the larger value. T can be int, float, length or percent. Int and float may be mixed.",
    ),
    math(
        MathFunction::Clamp,
        &[
            Parameter::new("value: T"),
            Parameter::new("min: T"),
            Parameter::new("max: T"),
        ],
        "T",
        "Limits a value to the interval formed by the bounds. Reversed bounds are swapped. Supports int, float, length and percent.",
    ),
    math(
        MathFunction::Abs,
        &[Parameter::new("value: T")],
        "T",
        "Returns the magnitude, preserving the unit. The most negative integer saturates to the largest integer.",
    ),
    math(
        MathFunction::Floor,
        &[Parameter::new("value: int | float")],
        "int",
        "Rounds down to an integer. Values outside the integer range saturate.",
    ),
    math(
        MathFunction::Ceil,
        &[Parameter::new("value: int | float")],
        "int",
        "Rounds up to an integer. Values outside the integer range saturate.",
    ),
    math(
        MathFunction::Mod,
        &[Parameter::new("value: T"), Parameter::new("divisor: T")],
        "T",
        "Returns the Euclidean remainder. T can be int, float, length or percent. For a zero divisor, returns 0 for integers and NaN otherwise.",
    ),
    math(
        MathFunction::BitAnd,
        &[
            Parameter::with_type("left: int", &Type::Int),
            Parameter::with_type("right: int", &Type::Int),
        ],
        "int",
        "Intersects the bits of two signed 64-bit integers.",
    ),
    math(
        MathFunction::BitOr,
        &[
            Parameter::with_type("left: int", &Type::Int),
            Parameter::with_type("right: int", &Type::Int),
        ],
        "int",
        "Combines the bits of two signed 64-bit integers.",
    ),
    math(
        MathFunction::Sign,
        &[NUMBER],
        "float",
        "Returns -1 for negative values, 1 for positive values, and 0 for either signed zero.",
    ),
    math(
        MathFunction::Sqrt,
        &[NUMBER],
        "float",
        "Returns the square root.",
    ),
    math(
        MathFunction::Pow,
        &[
            Parameter::with_type("base: float", &Type::Float),
            Parameter::with_type("exponent: float", &Type::Float),
        ],
        "float",
        "Raises the base to the exponent.",
    ),
    math(
        MathFunction::Exp,
        &[NUMBER],
        "float",
        "Raises e to the given power.",
    ),
    math(
        MathFunction::Ln,
        &[NUMBER],
        "float",
        "Returns the natural logarithm.",
    ),
    math(
        MathFunction::Log,
        &[NUMBER, Parameter::with_type("base: float", &Type::Float)],
        "float",
        "Returns the logarithm in the given base.",
    ),
    math(
        MathFunction::Sin,
        &[Parameter::with_type("radians: float", &Type::Float)],
        "float",
        "Returns the sine of an angle in radians.",
    ),
    math(
        MathFunction::Cos,
        &[Parameter::with_type("radians: float", &Type::Float)],
        "float",
        "Returns the cosine of an angle in radians.",
    ),
    math(
        MathFunction::Tan,
        &[Parameter::with_type("radians: float", &Type::Float)],
        "float",
        "Returns the tangent of an angle in radians.",
    ),
    math(
        MathFunction::Asin,
        &[NUMBER],
        "float",
        "Returns the inverse sine in radians.",
    ),
    math(
        MathFunction::Acos,
        &[NUMBER],
        "float",
        "Returns the inverse cosine in radians.",
    ),
    math(
        MathFunction::Atan,
        &[NUMBER],
        "float",
        "Returns the inverse tangent in radians.",
    ),
    math(
        MathFunction::Atan2,
        &[
            Parameter::with_type("y: float", &Type::Float),
            Parameter::with_type("x: float", &Type::Float),
        ],
        "float",
        "Returns the angle from the positive x axis to (x, y), in radians.",
    ),
    math(
        MathFunction::Hypot,
        &[
            Parameter::with_type("x: float", &Type::Float),
            Parameter::with_type("y: float", &Type::Float),
        ],
        "float",
        "Returns the length of the hypotenuse.",
    ),
    math(
        MathFunction::ToRadians,
        &[Parameter::with_type("degrees: float", &Type::Float)],
        "float",
        "Converts degrees to radians.",
    ),
    math(
        MathFunction::ToDegrees,
        &[Parameter::with_type("radians: float", &Type::Float)],
        "float",
        "Converts radians to degrees.",
    ),
    math(
        MathFunction::IsFinite,
        &[NUMBER],
        "bool",
        "Returns true for finite numbers, excluding infinities and NaN.",
    ),
    string(
        StringFunction::Trim,
        &[TEXT],
        "string",
        "Removes leading and trailing Unicode whitespace.",
    ),
    string(
        StringFunction::IsEmpty,
        &[TEXT],
        "bool",
        "Returns true if the string contains no characters.",
    ),
    string(
        StringFunction::Contains,
        &[
            TEXT,
            Parameter::with_type("substring: string", &crate::ast::Type::String),
        ],
        "bool",
        "Checks for a case-sensitive substring.",
    ),
    string(
        StringFunction::StartsWith,
        &[
            TEXT,
            Parameter::with_type("prefix: string", &crate::ast::Type::String),
        ],
        "bool",
        "Checks for a case-sensitive prefix.",
    ),
    string(
        StringFunction::CharacterCount,
        &[TEXT],
        "int",
        "Counts Unicode grapheme clusters, including combined emoji and letters with combining marks.",
    ),
    string(
        StringFunction::EndsWith,
        &[TEXT, Parameter::with_type("suffix: string", &Type::String)],
        "bool",
        "Checks for a case-sensitive suffix.",
    ),
    string(
        StringFunction::ReplaceAll,
        &[
            TEXT,
            Parameter::with_type("from: string", &Type::String),
            Parameter::with_type("to: string", &Type::String),
        ],
        "string",
        "Replaces every non-overlapping occurrence of from with to.",
    ),
    string(
        StringFunction::Split,
        &[
            TEXT,
            Parameter::with_type("separator: string", &Type::String),
        ],
        "[string]",
        "Splits on a literal separator, preserving empty fields. An empty separator returns the original text as one field.",
    ),
    string(
        StringFunction::Join,
        &[
            Parameter::with_type("fields: [string]", &Type::StringList),
            Parameter::with_type("separator: string", &Type::String),
        ],
        "string",
        "Concatenates the fields with the separator between them. Bindings update when the fields change.",
    ),
    string(
        StringFunction::Table,
        &[
            Parameter::with_type("rows: int", &Type::Int),
            Parameter::with_type("columns: int", &Type::Int),
        ],
        "styled-text",
        "Create an empty rectangular table with insertion points on either side. Invalid sizes return empty text. Supports up to 64 columns and 4096 cells.",
    ),
    string(
        StringFunction::InlineImage,
        &[
            Parameter::with_type("source: image", &Type::Image),
            Parameter::with_type("description: string", &Type::String),
            Parameter::with_type("width: length", &Type::Length),
            Parameter::with_type("height: length", &Type::Length),
        ],
        "styled-text",
        "Creates one inline image from an application asset. Invalid dimensions or unavailable images use the description as text.",
    ),
    string(
        StringFunction::TextWithAlternatives,
        &[Parameter::with_type(
            "value: styled-text",
            &Type::StyledText,
        )],
        "string",
        "Replaces each inline image with its description for export. Editor offsets still refer to the original string.",
    ),
    string(
        StringFunction::FromMarkdown,
        &[TEXT],
        "styled-text",
        "Formats runtime Markdown and supported inline HTML. Invalid or unsupported markup is displayed literally. Images are never loaded.",
    ),
    string(
        StringFunction::FromHtml,
        &[TEXT],
        "styled-text",
        "Formats a supported HTML fragment. Invalid or unsupported markup is displayed literally. No scripts or external resources are loaded.",
    ),
    string(
        StringFunction::ToMarkdown,
        &[Parameter::with_type(
            "value: styled-text",
            &Type::StyledText,
        )],
        "string",
        "Exports Markdown with styled HTML blocks for rich formatting. Images contribute their descriptions.",
    ),
    string(
        StringFunction::ToHtml,
        &[Parameter::with_type(
            "value: styled-text",
            &Type::StyledText,
        )],
        "string",
        "Exports an escaped HTML fragment with inline styles and portable links. Other destinations remain inert text.",
    ),
    string(
        StringFunction::PlainText,
        &[Parameter::with_type(
            "value: styled-text",
            &Type::StyledText,
        )],
        "string",
        "Returns the visible characters of a styled value, without formatting or link destinations.",
    ),
    string(
        StringFunction::Lowercase,
        &[TEXT],
        "string",
        "Converts to Unicode lowercase.",
    ),
    string(
        StringFunction::Uppercase,
        &[TEXT],
        "string",
        "Converts to Unicode uppercase.",
    ),
    string(
        StringFunction::IsInt,
        &[TEXT],
        "bool",
        "Checks whether the trimmed string is an integer within the XR int range.",
    ),
    string(
        StringFunction::IsFloat,
        &[TEXT],
        "bool",
        "Checks whether the trimmed string is a finite number using a dot as decimal separator.",
    ),
    string(
        StringFunction::ToInt,
        &[TEXT, Parameter::with_type("fallback: int", &Type::Int)],
        "int",
        "Parses a signed integer or returns the provided fallback.",
    ),
    string(
        StringFunction::ToFloat,
        &[TEXT, Parameter::with_type("fallback: float", &Type::Float)],
        "float",
        "Parses a finite number using a dot as decimal separator or returns the provided fallback.",
    ),
    Function {
        namespace: "Model",
        member: "count",
        kind: FunctionKind::ModelCount,
        parameters: &[MODEL],
        result: Some("int"),
        documentation: "Returns the number of rows. Bindings update when rows are inserted or removed.",
    },
    Function {
        namespace: "Model",
        member: "is-empty",
        kind: FunctionKind::ModelIsEmpty,
        parameters: &[MODEL],
        result: Some("bool"),
        documentation: "Returns true when the model has no rows.",
    },
    Function {
        namespace: "Model",
        member: "at",
        kind: FunctionKind::ModelAt,
        parameters: &[
            MODEL,
            Parameter::with_type("index: int", &Type::Int),
            Parameter::new("fallback: Row"),
        ],
        result: Some("Row"),
        documentation: "Reads a zero-based row. Evaluates the fallback only if the row does not exist.",
    },
    Function {
        namespace: "Model",
        member: "sum-prefix",
        kind: FunctionKind::ModelSumPrefix,
        parameters: &[
            MODEL,
            Parameter::with_type("field: string", &Type::String),
            Parameter::with_type("end: int", &Type::Int),
            Parameter::with_type("sign: int", &Type::Int),
        ],
        result: Some("float"),
        documentation: "Sums a constant numeric field before the exclusive end index. Sign 0 includes all finite values, positive includes positive values, and negative includes negative values. Use rows[].field to sum a nested model.",
    },
    Function {
        namespace: "Model",
        member: "min-field",
        kind: FunctionKind::ModelMinField,
        parameters: &[
            MODEL,
            Parameter::with_type("field: string", &Type::String),
            Parameter::with_type("fallback: float", &Type::Float),
        ],
        result: Some("float"),
        documentation: "Returns the smallest finite numeric field, or the fallback. Use rows[].field for nested values or rows[] for nested row counts.",
    },
    Function {
        namespace: "Model",
        member: "max-field",
        kind: FunctionKind::ModelMaxField,
        parameters: &[
            MODEL,
            Parameter::with_type("field: string", &Type::String),
            Parameter::with_type("fallback: float", &Type::Float),
        ],
        result: Some("float"),
        documentation: "Returns the largest finite numeric field, or the fallback. Use rows[].field for nested values or rows[] for nested row counts.",
    },
    Function {
        namespace: "Model",
        member: "nearest-index",
        kind: FunctionKind::ModelNearestIndex,
        parameters: &[
            MODEL,
            Parameter::with_type("field: string", &Type::String),
            Parameter::with_type("target: float", &Type::Float),
        ],
        result: Some("int"),
        documentation: "Returns the first row nearest to the given finite numeric value, or -1.",
    },
    Function {
        namespace: "Model",
        member: "index-of",
        kind: FunctionKind::ModelIndexOf,
        parameters: &[
            MODEL,
            Parameter::with_type("field: string", &Type::String),
            Parameter::with_type("key: string", &Type::String),
        ],
        result: Some("int"),
        documentation: "Returns the first row whose string field exactly matches the key, or -1.",
    },
    Function {
        namespace: "Model",
        member: "filter",
        kind: FunctionKind::ModelFilter,
        parameters: &[
            MODEL,
            Parameter::with_type("field: string", &Type::String),
            TEXT,
        ],
        result: Some("[Row]"),
        documentation: "Projects a record model using a case-insensitive text search on a constant string field path. Preserves row keys.",
    },
    Function {
        namespace: "Model",
        member: "lookup",
        kind: FunctionKind::ModelLookup,
        parameters: &[
            MODEL,
            Parameter::with_type("field: string", &Type::String),
            Parameter::with_type("key: string", &Type::String),
        ],
        result: Some("[Row]"),
        documentation: "Looks up an exact string key on a constant field path. Preserves source order and row keys.",
    },
    Function {
        namespace: "Model",
        member: "sort-by",
        kind: FunctionKind::ModelSortBy,
        parameters: &[
            MODEL,
            Parameter::with_type("field: string", &Type::String),
            Parameter::with_type("descending: bool", &Type::Bool),
        ],
        result: Some("[Row]"),
        documentation: "Returns a read-only sorted projection of a record model by a constant int or string field path. Preserves row keys.",
    },
    model_edit(
        ModelEditKind::Append,
        &[WRITABLE_MODEL, MODEL_ROW],
        "Appends one typed row to a writable model. Existing rows keep their identities.",
    ),
    model_edit(
        ModelEditKind::Insert,
        &[WRITABLE_MODEL, MODEL_INDEX, MODEL_ROW],
        "Inserts a typed row before a zero-based index. The model length is a valid insertion index.",
    ),
    model_edit(
        ModelEditKind::Set,
        &[WRITABLE_MODEL, MODEL_INDEX, MODEL_ROW],
        "Replaces one row's data and keeps its identity.",
    ),
    model_edit(
        ModelEditKind::Remove,
        &[WRITABLE_MODEL, MODEL_INDEX],
        "Removes one row at a zero-based index. Other rows keep their identities.",
    ),
    model_edit(
        ModelEditKind::Move,
        &[
            WRITABLE_MODEL,
            Parameter::with_type("from: int", &Type::Int),
            Parameter::with_type("to: int", &Type::Int),
        ],
        "Moves one row to its final index while preserving its identity.",
    ),
    model_edit(
        ModelEditKind::Clear,
        &[WRITABLE_MODEL],
        "Removes all rows from the existing model in one operation.",
    ),
    color(
        ColorFunction::Rgb,
        RGB,
        "Creates an opaque color. Channels are clamped to 0–255.",
    ),
    color(
        ColorFunction::Rgba,
        RGBA,
        "Creates a color with a clamped opacity between 0 and 1.",
    ),
    color(
        ColorFunction::WithAlpha,
        &[COLOR, OPACITY],
        "Returns the color with its opacity replaced.",
    ),
    color(
        ColorFunction::Mix,
        &[
            COLOR,
            Parameter::with_type("other: color", &Type::Color),
            Parameter::with_type("amount: float", &Type::Float),
        ],
        "Interpolates RGBA channels from color to other. Amount is clamped to 0–1.",
    ),
    Function {
        namespace: "Dates",
        member: "is-valid",
        kind: FunctionKind::DateIsValid,
        parameters: &[DATE],
        result: Some("bool"),
        documentation: "Checks whether a date exists in the Gregorian calendar, with years from 1 to 9999.",
    },
    Function {
        namespace: "Dates",
        member: "add-days",
        kind: FunctionKind::DateAddDays,
        parameters: &[
            DATE,
            Parameter::with_type("days: int", &Type::Int),
            DATE_FALLBACK,
        ],
        result: Some("Date"),
        documentation: "Adds signed calendar days. Evaluates the fallback only when the input is invalid or the result is outside the supported years.",
    },
    Function {
        namespace: "Dates",
        member: "add-months",
        kind: FunctionKind::DateAddMonths,
        parameters: &[
            DATE,
            Parameter::with_type("months: int", &Type::Int),
            DATE_FALLBACK,
        ],
        result: Some("Date"),
        documentation: "Adds signed calendar months. Clamps the day to the end of the target month. Evaluates the fallback only when the input is invalid or the result is outside the supported years.",
    },
    Function {
        namespace: "Dates",
        member: "weekday",
        kind: FunctionKind::DateWeekday,
        parameters: &[DATE],
        result: Some("int"),
        documentation: "Returns the ISO weekday, Monday (1) through Sunday (7), or 0 for an invalid date.",
    },
    Function {
        namespace: "Dates",
        member: "parse-iso",
        kind: FunctionKind::DateParseIso,
        parameters: &[
            Parameter::with_type("text: string", &Type::String),
            DATE_FALLBACK,
        ],
        result: Some("Date"),
        documentation: "Parses an ASCII YYYY-MM-DD Gregorian date. Evaluates the fallback only for invalid or incomplete input.",
    },
    Function {
        namespace: "Dates",
        member: "is-selectable",
        kind: FunctionKind::DateIsSelectable,
        parameters: &[
            DATE,
            Parameter::with_type("minimum: Date", &Type::Date),
            Parameter::with_type("maximum: Date", &Type::Date),
            Parameter::with_type("disabled-weekdays: [int]", &Type::IntList),
            Parameter::with_type("disabled-dates: [Date]", &Type::DateList),
        ],
        result: Some("bool"),
        documentation: "Tests the date against the same bounds, disabled weekdays, and disabled dates used by Calendar and DatePickerPopup.",
    },
    Function {
        namespace: "Dates",
        member: "months",
        kind: FunctionKind::DateMonths,
        parameters: &[
            Parameter::with_type("from: Date", &Type::Date),
            Parameter::with_type("to: Date", &Type::Date),
        ],
        result: Some("[Date]"),
        documentation: "Returns the first day of each month intersecting the inclusive date range. Invalid or reversed ranges return an empty model.",
    },
    Function {
        namespace: "Dates",
        member: "month-index",
        kind: FunctionKind::DateMonthIndex,
        parameters: &[
            Parameter::with_type("from: Date", &Type::Date),
            Parameter::with_type("to: Date", &Type::Date),
            DATE,
        ],
        result: Some("int"),
        documentation: "Returns the zero-based index of the date's month in Dates.months(from, to), or -1 when the month or date is invalid.",
    },
    Function {
        namespace: "Times",
        member: "parse-iso",
        kind: FunctionKind::TimeParseIso,
        parameters: &[
            Parameter::with_type("text: string", &Type::String),
            Parameter::with_type("fallback: Time", &Type::Time),
        ],
        result: Some("Time"),
        documentation: "Parses ASCII HH:mm or HH:mm:ss. Omitted seconds are zero. Invalid input evaluates the fallback.",
    },
    Function {
        namespace: "Times",
        member: "is-valid-iso",
        kind: FunctionKind::TimeIsValidIso,
        parameters: &[Parameter::with_type("text: string", &Type::String)],
        result: Some("bool"),
        documentation: "Checks that an ASCII HH:mm or HH:mm:ss string represents a time of day.",
    },
    Function {
        namespace: "Times",
        member: "format-iso",
        kind: FunctionKind::TimeFormatIso,
        parameters: &[
            Parameter::with_type("time: Time", &Type::Time),
            Parameter::with_type("show-seconds: bool", &Type::Bool),
        ],
        result: Some("string"),
        documentation: "Formats a time as zero-padded HH:mm or HH:mm:ss in 24-hour notation.",
    },
    Function {
        namespace: "Times",
        member: "in-range",
        kind: FunctionKind::TimeInRange,
        parameters: &[
            Parameter::with_type("time: Time", &Type::Time),
            Parameter::with_type("minimum: Time", &Type::Time),
            Parameter::with_type("maximum: Time", &Type::Time),
        ],
        result: Some("bool"),
        documentation: "Checks the inclusive time range used by TimePickerPopup. Reversed ranges contain no times.",
    },
    Function {
        namespace: "System",
        member: "color-scheme",
        kind: FunctionKind::SystemAppearance(SystemAppearanceProperty::ColorScheme),
        parameters: &[],
        result: Some("ColorScheme"),
        documentation: "Returns the host's current light or dark appearance. Returns ColorScheme.system when the host has not supplied a preference. Updates when the host appearance changes.",
    },
    Function {
        namespace: "System",
        member: "layout-direction",
        kind: FunctionKind::SystemAppearance(SystemAppearanceProperty::LayoutDirection),
        parameters: &[],
        result: Some("LayoutDirection"),
        documentation: "Returns the host's layout direction. Defaults to left-to-right. Updates when the host direction changes.",
    },
    Function {
        namespace: "System",
        member: "increased-contrast",
        kind: FunctionKind::SystemAppearance(SystemAppearanceProperty::IncreasedContrast),
        parameters: &[],
        result: Some("bool"),
        documentation: "Returns whether the host requests increased contrast. Updates when the host preference changes.",
    },
    Function {
        namespace: "System",
        member: "reduce-motion",
        kind: FunctionKind::SystemAppearance(SystemAppearanceProperty::ReduceMotion),
        parameters: &[],
        result: Some("bool"),
        documentation: "Returns whether the host requests reduced motion. Updates when the host preference changes.",
    },
    Function {
        namespace: "I18n",
        member: "locale",
        kind: FunctionKind::Locale,
        parameters: &[],
        result: Some("string"),
        documentation: "Returns the negotiated catalog locale. Without a catalog, returns the requested locale or und. Updates when the UI language changes.",
    },
    Function {
        namespace: "I18n",
        member: "format-number",
        kind: FunctionKind::FormatNumber,
        parameters: &[
            Parameter::new("value: int | float"),
            Parameter::with_type("decimals: int", &Type::Int),
        ],
        result: Some("string"),
        documentation: "Formats a number with localized digits and grouping. The decimal count is clamped to 0–20. Uses the requested UI locale, or the catalog default if none was requested.",
    },
    Function {
        namespace: "I18n",
        member: "parse-number",
        kind: FunctionKind::ParseNumber,
        parameters: &[TEXT, Parameter::with_type("fallback: float", &Type::Float)],
        result: Some("float"),
        documentation: "Parses a localized decimal number, with or without locale-specific grouping. Returns the fallback for invalid or non-finite input. Uses the requested UI locale, or the catalog default if none was requested.",
    },
    Function {
        namespace: "Math",
        member: "round",
        kind: FunctionKind::Round,
        parameters: &[Parameter::new("value: int | float")],
        result: Some("int"),
        documentation: "Rounds to the nearest integer, with ties away from zero. Values outside the integer range saturate.",
    },
    Function {
        namespace: "Strings",
        member: "format",
        kind: FunctionKind::Format,
        parameters: &[
            Parameter::new("template: string literal"),
            Parameter::new("values..."),
        ],
        result: Some("string"),
        documentation: "Formats values into sequential `{}` placeholders. Use `{{` and `}}` for literal braces. Use `{:.2}` for two decimal places. The compiler checks the template and argument count.",
    },
    Function {
        namespace: "Log",
        member: "write",
        kind: FunctionKind::Log,
        parameters: &[
            Parameter::with_type("level: LogLevel", &crate::ast::Type::LogLevel),
            Parameter::with_type("message: string", &crate::ast::Type::String),
        ],
        result: None,
        documentation: "Emits a structured `xrack::ui` event at the specified level. Use it as a statement in an effectful handler or callback.",
    },
    log_at(
        "trace",
        "Emits a trace-level UI event. Shorthand for `Log.write(LogLevel.trace, message)`.",
    ),
    log_at(
        "debug",
        "Emits a debug-level UI event. Shorthand for `Log.write(LogLevel.debug, message)`.",
    ),
    log_at(
        "info",
        "Emits an info-level UI event. Shorthand for `Log.write(LogLevel.info, message)`.",
    ),
    log_at(
        "warn",
        "Emits a warning-level UI event. Shorthand for `Log.write(LogLevel.warn, message)`.",
    ),
    log_at(
        "error",
        "Emits an error-level UI event. Shorthand for `Log.write(LogLevel.error, message)`.",
    ),
];
