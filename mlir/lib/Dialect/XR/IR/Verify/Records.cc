#include "Controls.h"
#include "Module.h"
#include "mlir/IR/Builders.h"
#include "mlir/IR/OpImplementation.h"
#include "xrack/Dialect/XR/IR/ItemSchema.h"
#include "xrack/Dialect/XR/IR/XrackDialect.h"
#include "llvm/ADT/ArrayRef.h"
#include "llvm/ADT/DenseSet.h"
#include "llvm/ADT/STLExtras.h"
#include "llvm/ADT/SmallVector.h"
#include "llvm/ADT/StringExtras.h"
#include "llvm/ADT/StringMap.h"
#include "llvm/ADT/StringSet.h"
#include "llvm/ADT/StringSwitch.h"
#include "llvm/ADT/Twine.h"
#include "llvm/Support/JSON.h"
#include <algorithm>
#include <initializer_list>
#include <optional>
#include <utility>

namespace xrack::dialect {
using namespace ::mlir;
using namespace verification;

using Fields = llvm::SmallVector<std::pair<std::string, std::string>>;
using Records = llvm::StringMap<Fields>;

struct EnumVariantLayout {
  bool tuple = false;
  Fields fields;
};
using EnumLayouts = llvm::StringMap<llvm::SmallVector<EnumVariantLayout>>;

static bool recordIdentifier(llvm::StringRef name) {
  if (name.empty() || name.starts_with("__") ||
      llvm::StringSwitch<bool>(name)
          .Cases({"_", "self", "Self", "super", "crate", "root"}, true)
          .Default(false))
    return false;
  return (llvm::isAlpha(name.front()) || name.front() == '_') &&
         llvm::all_of(name, [](char c) {
           return llvm::isAlnum(c) || c == '_' || c == '-';
         });
}

static bool recordScalarType(llvm::StringRef type) {
  return llvm::StringSwitch<bool>(type)
      .Cases({"int", "float", "bool", "string", "styled-text", "length", "color", "brush",
              "point2d", "vector2d", "transform2d", "transform3d", "Point2D", "Vector2D", "Transform2D", "Transform3D",
              "point3d", "Point3D", "vector3d", "Vector3D", "quaternion3d", "Quaternion3D", "rotationtrack3d", "RotationTrack3D", "hit3d", "Hit3D",
              "projectedpoint3d", "ProjectedPoint3D", "surfaceanchor3d", "SurfaceAnchor3D", "viewray3d", "ViewRay3D", "bounds2d", "Bounds2D", "renderstats3d", "RenderStats3D", "instance3d", "Instance3D", "instancetable3d", "InstanceTable3D", "texturedata2d", "TextureData2D", "texturedata3d", "TextureData3D", "meshasset3d", "MeshAsset3D", "meshnode3d", "MeshNode3D", "meshmaterial3d", "MeshMaterial3D", "bounds3d", "Bounds3D", "walkresult3d", "WalkResult3D",
              "physicsworld3d", "PhysicsWorld3D", "scenemodel3d", "SceneModel3D", "physicscontact3d", "PhysicsContact3D",
              "physicshit3d", "PhysicsHit3D",
              "image", "LogLevel", "ImageFit", "ImageTileMode", "ImageHorizontalAlignment", "ImageVerticalAlignment", "ImageRendering", "ButtonDisplay",
              "LayoutAlignment", "CrossAxisAlignment",
              "Orientation", "FlickDirection", "FlickBoundsBehavior", "FlickBoundsMovement", "LayoutDirection", "FlexboxLayoutDirection", "FlexboxLayoutWrap", "DialInputMode", "ScrollBarPolicy", "ScrollSnapMode", "ScrollAlignment", "TextWrap", "MouseSelectionMode", "InputValidity",
              "TextHorizontalAlignment", "TextVerticalAlignment", "TextOverflow", "InputType", "InputPurpose", "KeyboardCapitalization", "ReturnKey", "AccessibleLive", "CursorShape", "ColorScheme", "ApplicationState", "SceneToneMap", "FileDialogMode", "MessageLevel", "MessageButtons",
              "DialogRole", "StandardButtonKind", "SwipeSide", "DragAction", "KeyEvent", "KeyModifiers", "WheelEvent", "PointerEvent", "PointerEventKind", "PointerButton", "PointerButtons", "TouchPoint", "EventResult", "FocusReason", "DrawerEdge", "PopupPlacement", "SelectionTarget", "SelectionGesture", "Date", "Time", "Font", "CheckState"},
             true)
      .Default(false);
}

static std::optional<llvm::StringRef> recordListElement(llvm::StringRef type) {
  if (type.consume_front("[") && type.consume_back("]") && recordIdentifier(type))
    return type;
  return std::nullopt;
}

static bool scalarListType(llvm::StringRef type) {
  // Begin generated host types from bindings/host/types.json
  return type == "[int]" || type == "[string]" || type == "[Date]";
  // End generated host types
}

static bool validRecordFieldType(llvm::StringRef type) {
  if (recordScalarType(type) || scalarListType(type) || recordIdentifier(type))
    return true;
  auto element = recordListElement(type);
  return element && !recordScalarType(*element);
}

static LogicalResult indexRecord(RecordDeclOp record, Records &records, EnumLayouts &enums) {
  if (!recordIdentifier(record.getSymName()) ||
      recordScalarType(record.getSymName()))
    return record.emitOpError("invalid record name");
  auto parsed = llvm::json::parse(record.getFields());
  if (!parsed) {
    llvm::consumeError(parsed.takeError());
    return record.emitOpError("invalid record fields");
  }
  auto *array = parsed->getAsArray();
  if (!array || array->empty())
    return record.emitOpError("requires at least one record field");
  Fields fields;
  llvm::StringSet<> names;
  for (auto &value : *array) {
    auto *object = value.getAsObject();
    auto name = object ? object->getString("name") : std::nullopt;
    auto type = object ? object->getString("ty") : std::nullopt;
    auto rustName = name.value_or("").str();
    std::replace(rustName.begin(), rustName.end(), '-', '_');
    if (!name || !recordIdentifier(*name) || !names.insert(rustName).second ||
        !type || !validRecordFieldType(*type))
      return record.emitOpError(
          "record fields require unique names and supported types");
    fields.emplace_back(name->str(), type->str());
  }
  if (auto variants = record->getAttrOfType<ArrayAttr>("variants")) {
    if (variants.empty() || fields.size() != 1 ||
        fields.front().first != "discriminant" || fields.front().second != "int")
      return record.emitOpError("an enum requires variants and an integer discriminant");
    llvm::StringSet<> variantNames;
    for (Attribute variant : variants) {
      auto name = dyn_cast<StringAttr>(variant);
      if (!name || !recordIdentifier(name.getValue()))
        return record.emitOpError("invalid enum variant name");
      auto normalized = name.getValue().str();
      std::replace(normalized.begin(), normalized.end(), '-', '_');
      if (!variantNames.insert(normalized).second)
        return record.emitOpError("duplicate enum variant ") << name.getValue();
    }
    llvm::SmallVector<EnumVariantLayout> layouts;
    if (auto payloads = record->getAttrOfType<StringAttr>("variant_payloads")) {
      auto parsed = llvm::json::parse(payloads.getValue());
      if (!parsed) {
        llvm::consumeError(parsed.takeError());
        return record.emitOpError("invalid enum payload schema");
      }
      auto *array = parsed->getAsArray();
      if (!array || array->size() != variants.size())
        return record.emitOpError("enum payloads must match the declared variants");
      for (auto [index, value] : llvm::enumerate(*array)) {
        const auto *variant = value.getAsObject();
        auto name = variant ? variant->getString("name") : std::nullopt;
        auto shape = variant ? variant->getString("shape") : std::nullopt;
        const auto *payload = variant ? variant->getArray("fields") : nullptr;
        if (!name || *name != cast<StringAttr>(variants[index]).getValue() ||
            !shape || !payload ||
            (*shape != "unit" && *shape != "tuple" && *shape != "named") ||
            ((*shape == "unit") != payload->empty()))
          return record.emitOpError("invalid variant payload declaration");
        EnumVariantLayout layout;
        layout.tuple = *shape == "tuple";
        llvm::StringSet<> fieldNames;
        for (auto [fieldIndex, value] : llvm::enumerate(*payload)) {
          const auto *field = value.getAsObject();
          auto fieldName = field ? field->getString("name") : std::nullopt;
          auto type = field ? field->getString("ty") : std::nullopt;
          auto normalized = fieldName.value_or("").str();
          std::replace(normalized.begin(), normalized.end(), '-', '_');
          auto positional = ("_" + llvm::Twine(fieldIndex)).str();
          if (!fieldName || !recordIdentifier(*fieldName) ||
              *fieldName == "discriminant" || !fieldNames.insert(normalized).second ||
              (layout.tuple && *fieldName != positional) ||
              !type || !validRecordFieldType(*type))
            return record.emitOpError("invalid enum payload field");
          layout.fields.emplace_back(fieldName->str(), type->str());
        }
        layouts.push_back(std::move(layout));
      }
    } else {
      layouts.resize(variants.size());
    }
    enums.try_emplace(record.getSymName(), std::move(layouts));
  } else if (record->hasAttr("variant_payloads")) {
    return record.emitOpError("payloads require an enum declaration");
  }
  if (!records.try_emplace(record.getSymName(), std::move(fields)).second)
    return record.emitOpError("duplicate record ") << record.getSymName();
  return success();
}

static LogicalResult verifyRecordLayouts(ModuleOp module, const Records &records,
                                         const EnumLayouts &enums) {
  llvm::StringMap<RecordDeclOp> declarations;
  for (auto record : module.getBody()->getOps<RecordDeclOp>())
    declarations.try_emplace(record.getSymName(), record);
  llvm::StringSet<> active, done;
  auto visit = [&](auto &&visit, RecordDeclOp record) -> LogicalResult {
    auto name = record.getSymName();
    if (done.contains(name))
      return success();
    if (!active.insert(name).second)
      return record.emitOpError("cyclic record layout involving ") << name;
    auto visitFields = [&](const Fields &fields) -> LogicalResult {
      for (const auto &field : fields) {
        llvm::StringRef type = field.second;
        if (recordScalarType(type) || scalarListType(type))
          continue;
        auto target = declarations.find(recordListElement(type).value_or(type));
        if (target == declarations.end())
          return record.emitOpError("unknown record type ") << field.second;
        if (failed(visit(visit, target->second)))
          return failure();
      }
      return success();
    };
    if (failed(visitFields(records.find(name)->second)))
      return failure();
    if (auto found = enums.find(name); found != enums.end())
      for (auto &variant : found->second)
        if (failed(visitFields(variant.fields)))
          return failure();
    active.erase(name);
    done.insert(name);
    return success();
  };
  for (auto record : module.getBody()->getOps<RecordDeclOp>())
    if (failed(visit(visit, record)))
      return failure();
  return success();
}

static std::optional<llvm::StringRef> recordFieldType(
    const Records &records, const EnumLayouts &enums, llvm::StringRef record, llvm::StringRef path) {
  while (!path.empty()) {
    if (enums.contains(record))
      return std::nullopt;
    auto schema = records.find(record);
    if (schema == records.end())
      return std::nullopt;
    auto [name, rest] = path.split('.');
    auto field = llvm::find_if(schema->second, [&](const auto &entry) {
      return entry.first == name;
    });
    if (field == schema->second.end())
      return std::nullopt;
    if (name.size() == path.size())
      return field->second;
    record = field->second;
    path = rest;
  }
  return std::nullopt;
}

static bool numericModelField(const Records &records, const EnumLayouts &enums,
                              llvm::StringRef record, llvm::StringRef path,
                              bool allowNested, bool allowCount) {
  if (auto count = path; count.consume_back("[]")) {
    auto type = recordFieldType(records, enums, record, count);
    return allowCount && type && recordListElement(*type).has_value();
  }
  if (auto split = path.find("[]."); split != llvm::StringRef::npos) {
    if (!allowNested)
      return false;
    auto model = recordFieldType(records, enums, record, path.take_front(split));
    auto row = model ? recordListElement(*model) : std::nullopt;
    if (!row)
      return false;
    record = *row;
    path = path.drop_front(split + 3);
  }
  auto type = recordFieldType(records, enums, record, path);
  return type == "int" || type == "float";
}

static LogicalResult verifyStandardTable(ElementOp table, const Records &records, const EnumLayouts &enums) {
  auto &body = table.getBody().front();
  auto bindings = body.getOps<BindOp>();
  auto model = llvm::find_if(bindings, [](BindOp bind) {
    return bind.getName() == "model";
  });
  if (model == bindings.end())
    return table.emitOpError("missing record model");
  auto record = dyn_cast<RecordListType>((*model).getInput().getType());
  if (!record)
    return (*model).emitOpError("requires a record list");
  if (!records.contains(record.getName()))
    return (*model).emitOpError("unknown record type ") << record.getName();
  auto verifyField = [&](BindOp field) -> LogicalResult {
    auto literal = field.getInput().getDefiningOp<LiteralOp>();
    if (!literal)
      return field.emitOpError("field requires a constant string");
    auto parsed = llvm::json::parse(literal.getValue());
    if (!parsed) {
      llvm::consumeError(parsed.takeError());
      return field.emitOpError("field requires a constant string");
    }
    auto name = parsed->getAsString();
    if (!name)
      return field.emitOpError("field requires a constant string");
    auto type = recordFieldType(records, enums, record.getName(), *name);
    if (!type)
      return field.emitOpError("record has no field ") << *name;
    if (!llvm::StringSwitch<bool>(*type)
             .Cases({"string", "int", "float", "bool", "Date", "Time"}, true)
             .Default(false))
      return field.emitOpError("field requires a string, int, float, bool, Date or Time field");
    return success();
  };
  for (auto bind : bindings)
    if (bind.getName() == "row-header-field" && failed(verifyField(bind)))
      return failure();
  for (auto column : body.getOps<ElementOp>()) {
    if (column.getItemKind() != ItemKind::TableColumn)
      continue;
    auto columnBindings = column.getBody().front().getOps<BindOp>();
    auto role = llvm::find_if(columnBindings, [](BindOp bind) {
      return bind.getName() == "field";
    });
    if (role == columnBindings.end())
      return column.emitOpError("missing record field");
    if (failed(verifyField(*role)))
      return failure();
  }
  return success();
}

static FailureOr<std::string> comboRole(BindOp binding, llvm::StringRef fallback) {
  if (!binding)
    return fallback.str();
  if (auto literal = binding.getInput().getDefiningOp<LiteralOp>()) {
    auto parsed = llvm::json::parse(literal.getValue());
    if (parsed) {
      if (auto role = parsed->getAsString())
        return role->str();
    } else {
      llvm::consumeError(parsed.takeError());
    }
  }
  binding.emitOpError("ComboBox role requires a constant string");
  return failure();
}

static LogicalResult verifyComboModel(ElementOp combo, const Records &records, const EnumLayouts &enums,
                                      ComboValueTypes &comboValues) {
  auto &body = combo.getBody().front();
  auto kind = combo.getItemKind();
  BindOp model, textRole, valueRole, enabledRole;
  for (auto bind : body.getOps<BindOp>()) {
    if (bind.getName() == "model") model = bind;
    if (bind.getName() == "text-role") textRole = bind;
    if (bind.getName() == "value-role") valueRole = bind;
    if (bind.getName() == "enabled-role") enabledRole = bind;
  }
  auto record = model ? dyn_cast<RecordListType>(model.getInput().getType()) : RecordListType();
  if (!record && (textRole || valueRole || enabledRole))
    return combo.emitOpError() << kind << " roles require a record model";

  std::string expected = "string";
  if (record) {
    auto text = comboRole(textRole, "text");
    if (failed(text)) return failure();
    auto value = comboRole(valueRole, *text);
    if (failed(value)) return failure();
    if (!records.contains(record.getName()))
      return model.emitOpError("unknown record type ") << record.getName();
    if (recordFieldType(records, enums, record.getName(), *text) != "string")
      return model.emitOpError() << kind << " text-role requires a string field named " << *text;
    if (enabledRole) {
      auto enabled = comboRole(enabledRole, "");
      if (failed(enabled)) return failure();
      if (recordFieldType(records, enums, record.getName(), *enabled) != "bool")
        return enabledRole.emitOpError("ComboBox enabled-role requires a bool field named ") << *enabled;
    }
    auto type = recordFieldType(records, enums, record.getName(), *value);
    if (!type ||
        !llvm::StringSwitch<bool>(*type).Cases({"string", "int", "float", "bool", "Date", "Time"}, true).Default(false))
      return model.emitOpError() << kind << " value-role requires a scalar field named " << *value;
    expected = type->str();
  }

  if (kind == ItemKind::ComboBox || record)
    comboValues.try_emplace(combo.getOperation(), expected);
  bool byIndex = false;
  bool byValue = false;
  for (Operation &child : body) {
    if (isa<BindOp, ControlLinkOp>(child)) {
      auto name = child.getAttrOfType<StringAttr>("name").getValue();
      byIndex |= name == "current-index";
      byValue |= name == "current-value";
      if (name == "current-value") {
        if ((kind == ItemKind::Tumbler || kind == ItemKind::PathView) &&
            !record)
          return child.emitOpError() << "current-value requires a record " << kind << " model";
        if (comboValueTypeName(child.getOperand(0).getType()) != expected)
          return child.emitOpError() << kind << " current-value requires " << expected;
      }
    }
    if (auto handler = dyn_cast<HandlerOp>(child); handler && handler.getName() == "value-selected") {
      if (!record)
        return handler.emitOpError() << "value-selected requires a record " << kind << " model";
      auto parameters = llvm::json::parse(handler.getParameters());
      if (!parameters) {
        llvm::consumeError(parameters.takeError());
        return handler.emitOpError("value-selected requires one parameter");
      }
      auto *args = parameters->getAsArray();
      auto *arg = args && args->size() == 1 ? args->front().getAsObject() : nullptr;
      if (!arg || !arg->getString("name") || arg->getString("ty") != expected)
        return handler.emitOpError() << kind << " value-selected requires one " << expected << " parameter";
    }
  }
  if ((kind == ItemKind::Tumbler || kind == ItemKind::PathView) && byIndex &&
      byValue)
    return combo.emitOpError() << kind << " selection accepts either current-index or current-value";
  return success();
}

static LogicalResult verifyViewRecordField(ElementOp element, const Records &records, const EnumLayouts &enums,
                                           llvm::StringRef property, llvm::StringRef expected) {
  auto &body = element.getBody().front();
  BindOp role;
  Value model;
  bool hasFilterText = false;
  for (auto bind : body.getOps<BindOp>()) {
    hasFilterText |= bind.getName() == "filter-text";
    if (bind.getName() == property) {
      if (role)
        return bind.emitOpError("duplicate ") << property;
      role = bind;
    } else if (bind.getName() == "model")
      model = bind.getInput();
  }
  if (!role) {
    if (property == "filter-field" && hasFilterText)
      return element.emitOpError()
             << element.getItemKind() << " filter-text requires filter-field";
    return success();
  }
  if (element.getItemKind() != ItemKind::StandardListView &&
      element.getItemKind() != ItemKind::StandardTableView) {
    model = Value{};
    for (auto &child : body)
      if (isa<ElementOp, InstanceOp>(child) && !child.getRegion(0).empty())
        for (auto repeat : child.getRegion(0).front().getOps<RepeatOp>())
          model = repeat.getInput();
  }
  auto record = model ? dyn_cast<RecordListType>(model.getType()) : RecordListType();
  if (!record)
    return role.emitOpError() << property << " requires a record model";
  auto literal = role.getInput().getDefiningOp<LiteralOp>();
  if (!literal)
    return role.emitOpError() << property << " requires a constant string";
  auto parsed = llvm::json::parse(literal.getValue());
  if (!parsed) {
    llvm::consumeError(parsed.takeError());
    return role.emitOpError() << property << " requires a constant string";
  }
  auto name = parsed->getAsString();
  if (!name)
    return role.emitOpError() << property << " requires a constant string";
  if (recordFieldType(records, enums, record.getName(), *name) != expected)
    return role.emitOpError() << property << " requires a " << expected << " field named " << *name;
  return success();
}

static LogicalResult verifyEnumOperations(Operation *op,
                                         const EnumLayouts &enums) {
  if (auto make = dyn_cast<EnumConstructOp>(op)) {
    auto type = cast<RecordType>(make.getResult().getType());
    auto layout = enums.find(type.getName());
    if (layout == enums.end() || make.getTag() >= layout->second.size())
      return op->emitOpError("unknown enum variant");
    const auto &variant = layout->second[make.getTag()];
    if (make.getFields().size() != variant.fields.size() ||
        make.getPayload().size() != variant.fields.size())
      return op->emitOpError("wrong enum payload field count");
    llvm::StringSet<> seen;
    for (auto [index, entry] : llvm::enumerate(llvm::zip(make.getFields(), make.getPayload()))) {
      auto name = dyn_cast<StringAttr>(std::get<0>(entry));
      auto field = llvm::find_if(variant.fields, [&](const auto &field) {
        return name && field.first == name.getValue();
      });
      if (field == variant.fields.end() || !seen.insert(name.getValue()).second ||
          (variant.tuple && field->first != variant.fields[index].first) ||
          !matchesDeclaredType(std::get<1>(entry).getType(), field->second))
        return op->emitOpError("invalid enum payload field or type");
    }
  } else if (auto match = dyn_cast<EnumMatchOp>(op)) {
    auto type = cast<RecordType>(match.getSubject().getType());
    auto layout = enums.find(type.getName());
    if (layout == enums.end() ||
        static_cast<size_t>(std::distance(match.getBody().front().getOps<EnumCaseOp>().begin(),
                                         match.getBody().front().getOps<EnumCaseOp>().end())) !=
            layout->second.size())
      return op->emitOpError("match must cover all variants of its enum type");
  } else if (auto legacy = dyn_cast<MatchEnumOp>(op)) {
    Value tag = legacy.getTag();
    if (auto literal = tag.getDefiningOp<LiteralOp>()) {
      unsigned index;
      if (!literal.getValue().getAsInteger(10, index) &&
          index < legacy.getArms().size())
        return success();
    } else if (auto field = tag.getDefiningOp<GetFieldOp>()) {
      auto type = cast<RecordType>(field.getInput().getType());
      auto layout = enums.find(type.getName());
      if (field.getValue() == "discriminant" && layout != enums.end() &&
          layout->second.size() == legacy.getArms().size())
        return success();
    }
    return op->emitOpError("legacy match requires a valid enum discriminant");
  } else if (auto parameter = dyn_cast<EnumParameterOp>(op)) {
    auto [scope, field] = parameter.getValue().rsplit('_');
    unsigned index;
    if (scope.empty() || field.getAsInteger(10, index))
      return op->emitOpError("invalid enum binding identifier");
    for (auto *parent = op->getParentOp(); parent; parent = parent->getParentOp()) {
      auto arm = dyn_cast<EnumCaseOp>(parent);
      if (!arm || arm.getName() != scope)
        continue;
      auto match = arm->getParentOfType<EnumMatchOp>();
      auto type = cast<RecordType>(match.getSubject().getType());
      auto layout = enums.find(type.getName());
      if (layout == enums.end() || arm.getOrdinal() >= layout->second.size())
        break;
      const auto &fields = layout->second[arm.getOrdinal()].fields;
      if (index >= fields.size() ||
          !matchesDeclaredType(parameter.getResult().getType(), fields[index].second))
        return op->emitOpError("invalid enum binding type or field index");
      return success();
    }
    return op->emitOpError("enum binding has no enclosing matching case");
  } else if (auto make = dyn_cast<MakeRecordOp>(op)) {
    auto type = cast<RecordType>(make.getResult().getType());
    if (auto layout = enums.find(type.getName()); layout != enums.end()) {
      auto literal = make.getFields().size() == 1
                         ? make.getFields().front().getDefiningOp<LiteralOp>()
                         : LiteralOp();
      unsigned index;
      if (!literal || literal.getValue().getAsInteger(10, index) ||
          index >= layout->second.size() || !layout->second[index].fields.empty())
        return op->emitOpError("legacy enum constructor requires a valid constant unit tag");
    }
  } else if (auto update = dyn_cast<UpdateRecordOp>(op)) {
    if (enums.contains(cast<RecordType>(update.getResult().getType()).getName()))
      return op->emitOpError("record updates cannot set an enum discriminant");
  }
  return success();
}

static LogicalResult verifySceneRecordFields(
    Operation *op, llvm::StringRef record, const Records &records, const EnumLayouts &enums,
    llvm::StringRef subject,
    std::initializer_list<std::pair<llvm::StringRef, llvm::StringRef>> fields,
    std::initializer_list<std::pair<llvm::StringRef, llvm::StringRef>> optionalFields) {
  for (const auto &[field, expected] : fields) {
    if (recordFieldType(records, enums, record, field) != expected)
      return op->emitOpError() << subject << " requires a " << expected << " field named " << field;
  }
  for (const auto &[field, expected] : optionalFields)
    if (auto actual = recordFieldType(records, enums, record, field);
        actual && *actual != expected)
      return op->emitOpError() << subject << " requires a " << expected << " field named " << field;
  return success();
}

static LogicalResult verifySceneRecords(
    Operation *op, Type type, const Records &records, const EnumLayouts &enums,
    llvm::StringRef subject,
    std::initializer_list<std::pair<llvm::StringRef, llvm::StringRef>> fields,
    std::initializer_list<std::pair<llvm::StringRef, llvm::StringRef>> optionalFields) {
  if (auto model = dyn_cast<RecordListType>(type))
    return verifySceneRecordFields(op, model.getName(), records, enums, subject, fields, optionalFields);
  return success();
}

static LogicalResult verifySceneScissor(BindOp binding, const Records &records,
                                        const EnumLayouts &enums) {
  auto record = dyn_cast<RecordType>(binding.getInput().getType());
  if (!record || !records.contains(record.getName()) || enums.contains(record.getName()))
    return binding.emitOpError("3D viewport scissor requires a rectangle record");
  for (llvm::StringRef field : {"x", "y", "width", "height"})
    if (recordFieldType(records, enums, record.getName(), field) != "length")
      return binding.emitOpError("3D viewport scissor requires a length field named ") << field;
  if (auto enabled = recordFieldType(records, enums, record.getName(), "enabled");
      enabled && *enabled != "bool")
    return binding.emitOpError("3D viewport scissor requires a bool field named enabled");
  return success();
}

static LogicalResult verifySceneSky(BindOp binding, const Records &records,
                                    const EnumLayouts &enums) {
  auto record = dyn_cast<RecordType>(binding.getInput().getType());
  if (!record || !records.contains(record.getName()) || enums.contains(record.getName()))
    return binding.emitOpError("3D sky input requires a sky record");
  for (const auto &[name, expected] :
       std::initializer_list<std::pair<llvm::StringRef, llvm::StringRef>>{
           {"enabled", "bool"}, {"resolution", "int"}, {"shader", "string"},
           {"shader-parameters", "vector3d"}, {"ibl-samples", "int"}, {"ibl-render-frames", "int"},
           {"skybox-mode", "string"},
           {"sky-horizon-color", "color"}, {"sky-top-color", "color"},
           {"ground-horizon-color", "color"}, {"ground-bottom-color", "color"},
           {"sky-curve", "float"}, {"ground-curve", "float"},
           {"sky-energy", "float"}, {"ground-energy", "float"},
           {"sun-color", "color"}, {"sun-curve", "float"}, {"sun-energy", "float"},
           {"sun-latitude", "float"}, {"sun-longitude", "float"},
           {"sun-angle-min", "float"}, {"sun-angle-max", "float"}}) {
    if (auto type = recordFieldType(records, enums, record.getName(), name); type && *type != expected)
      return binding.emitOpError("invalid 3D sky field ") << name << ", expected " << expected;
  }
  if (auto uniforms = recordFieldType(records, enums, record.getName(), "shader-uniforms")) {
    auto layout = records.find(*uniforms);
    if (layout == records.end() || enums.contains(*uniforms))
      return binding.emitOpError("3D sky shader-uniforms requires a record");
    for (const auto &[name, type] : layout->second)
      if (!llvm::is_contained(
              std::initializer_list<llvm::StringRef>{
                  "bool", "int", "float", "length", "percent", "point2d", "vector2d",
                  "point3d", "vector3d", "color", "quaternion3d", "transform2d"},
              llvm::StringRef(type)))
        return binding.emitOpError("invalid 3D sky uniform ") << name << " of type " << type;
  }
  if (auto inputs = recordFieldType(records, enums, record.getName(), "shader-textures")) {
    auto element = recordListElement(*inputs);
    if (!element)
      return binding.emitOpError("3D sky shader-textures requires a record list");
    auto data = recordFieldType(records, enums, *element, "data");
    auto texture = recordFieldType(records, enums, *element, "texture");
    if (data && *data != "texturedata2d" && *data != "texturedata3d")
      return binding.emitOpError("3D sky shader texture requires a texturedata2d or texturedata3d field named data");
    if (!data && texture != "string")
      return binding.emitOpError("3D sky shader texture requires a string texture or texture data");
    if (recordFieldType(records, enums, *element, "item") || recordFieldType(records, enums, *element, "capture"))
      return binding.emitOpError("3D sky shader textures use texture assets or direct texture data");
    for (llvm::StringRef name : {"texture", "color-space", "filter", "min-filter", "mag-filter",
                                 "mip-filter", "wrap-u", "wrap-v", "wrap-w"})
      if (auto field = recordFieldType(records, enums, *element, name); field && *field != "string")
        return binding.emitOpError("3D sky shader texture requires a string field named ") << name;
    if (auto enabled = recordFieldType(records, enums, *element, "enabled"); enabled && *enabled != "bool")
      return binding.emitOpError("3D sky shader texture requires a bool field named enabled");
    if (auto anisotropy = recordFieldType(records, enums, *element, "max-anisotropy"); anisotropy && *anisotropy != "int")
      return binding.emitOpError("3D sky shader texture requires an int field named max-anisotropy");
  }
  return success();
}

static LogicalResult verifyPreloadTextures(BindOp binding, const Records &records,
                                           const EnumLayouts &enums) {
  auto list = dyn_cast<RecordListType>(binding.getInput().getType());
  if (!list)
    return binding.emitOpError("preload-textures requires a record list");
  auto row = list.getName();
  auto field = [&](llvm::StringRef name) { return recordFieldType(records, enums, row, name); };
  auto data = field("data");
  auto texture = field("texture");
  auto volume = field("volume-data");
  if (volume && *volume != "texturedata3d")
    return binding.emitOpError("preload-textures volume-data requires texturedata3d");
  if ((data && *data != "texturedata2d" && *data != "texturedata3d") ||
      (!data && !volume && texture != "string"))
    return binding.emitOpError("preload-textures requires texturedata2d or texturedata3d data or a string texture");
  if (field("item") || field("capture"))
    return binding.emitOpError("preload-textures requires static textures");
  return verifySceneRecords(binding, list, records, enums, "3D texture preload", {},
                            {{"texture", "string"}, {"color-space", "string"}, {"filter", "string"},
                             {"wrap-u", "string"}, {"wrap-v", "string"}, {"wrap-w", "string"}, {"min-filter", "string"},
                             {"mag-filter", "string"}, {"mip-filter", "string"}, {"attachment", "string"},
                             {"enabled", "bool"}, {"max-anisotropy", "int"}});
}

static LogicalResult verifySceneMaterial(Operation *op, llvm::StringRef material,
                                         const Records &records, const EnumLayouts &enums) {
  auto style = records.find(material);
    if (style == records.end() || enums.contains(material))
      return op->emitOpError("3D model requires material to be a record");
    for (const auto &[name, expected] :
        std::initializer_list<std::pair<llvm::StringRef, llvm::StringRef>>{
          {"enabled", "bool"}, {"source-material", "meshmaterial3d"},
          {"vertex-colors", "bool"}, {"base-color", "color"}, {"metalness", "float"},
          {"material-shader", "string"}, {"light-probe", "string"},
          {"shader-parameters", "vector3d"}, {"shader-displacement", "float"},
          {"roughness", "float"}, {"glossiness", "float"}, {"material-workflow", "string"},
          {"emissive-color", "color"}, {"emissive-factor", "vector3d"}, {"emissive-strength", "float"},
          {"alpha-mode", "string"}, {"blend-mode", "string"}, {"depth-draw-mode", "string"}, {"cull-mode", "string"}, {"alpha-cutoff", "float"}, {"opacity", "float"},
          {"sheen-color", "color"}, {"sheen-roughness", "float"},
          {"subsurface", "float"}, {"subsurface-radius", "float"},
          {"hair-strength", "float"}, {"hair-tangent", "vector3d"},
          {"diffuse-transmission", "float"}, {"diffuse-transmission-color", "color"},
          {"iridescence-factor", "float"}, {"iridescence-index-of-refraction", "float"},
          {"iridescence-thickness-minimum", "float"}, {"iridescence-thickness-maximum", "float"},
          {"height-amount", "float"}, {"min-height-map-samples", "int"}, {"max-height-map-samples", "int"},
          {"invert-opacity-map-value", "bool"}, {"unlit", "bool"}, {"clearcoat", "float"}, {"clearcoat-roughness", "float"},
          {"transmission", "float"}, {"index-of-refraction", "float"},
          {"occlusion-amount", "float"}, {"specular-amount", "float"}, {"specular-tint", "float"},
          {"specular-color", "color"}, {"thickness", "float"},
          {"attenuation-color", "color"}, {"attenuation-distance", "float"},
          {"dispersion", "float"}, {"anisotropy-strength", "float"},
          {"anisotropy-rotation", "float"},
          {"fresnel-power", "float"}, {"fresnel-scale", "float"},
          {"fresnel-bias", "float"}, {"fresnel-scale-bias-enabled", "bool"},
          {"clearcoat-fresnel-power", "float"}, {"clearcoat-fresnel-scale", "float"},
          {"clearcoat-fresnel-bias", "float"}, {"clearcoat-fresnel-scale-bias-enabled", "bool"},
          {"point-size", "float"}, {"line-width", "float"}, {"normal-strength", "float"}, {"clearcoat-normal-strength", "float"}}) {
      auto field = recordFieldType(records, enums, material, name);
      if (field && *field != expected)
        return op->emitOpError("invalid 3D material field ") << name << ", expected " << expected;
    }
    if (auto inputs = recordFieldType(records, enums, material, "shader-textures")) {
      auto element = recordListElement(*inputs);
      if (!element ||
          (recordFieldType(records, enums, *element, "data") != "texturedata2d" &&
           recordFieldType(records, enums, *element, "data") != "texturedata3d" &&
           recordFieldType(records, enums, *element, "texture") != "string" &&
           recordFieldType(records, enums, *element, "item") != "string" &&
           recordFieldType(records, enums, *element, "capture") != "string"))
        return op->emitOpError("3D material shader-textures requires a record list with texturedata2d or texturedata3d data or a string texture, item or capture");
      if (auto data = recordFieldType(records, enums, *element, "data"); data && *data != "texturedata2d" && *data != "texturedata3d")
        return op->emitOpError("3D material shader texture requires a texturedata2d or texturedata3d field named data");
      for (llvm::StringRef name : {"texture", "item", "capture", "attachment", "filter", "min-filter", "mag-filter", "mip-filter", "wrap-u", "wrap-v", "wrap-w", "color-space"})
        if (auto field = recordFieldType(records, enums, *element, name); field && *field != "string")
          return op->emitOpError("3D material shader texture requires a string field named ") << name;
      if (auto enabled = recordFieldType(records, enums, *element, "enabled"); enabled && *enabled != "bool")
        return op->emitOpError("3D material shader texture requires a bool field named enabled");
    }
    for (llvm::StringRef name : {"base-color-channel", "emissive-channel", "metalness-channel", "roughness-channel", "glossiness-channel", "opacity-channel", "height-channel", "iridescence-channel", "iridescence-thickness-channel", "sheen-roughness-channel", "diffuse-transmission-channel", "occlusion-channel", "specular-channel", "specular-color-channel", "transmission-channel", "thickness-channel", "clearcoat-channel", "clearcoat-roughness-channel"}) {
      if (auto field = recordFieldType(records, enums, material, name);
          field && *field != "string")
        return op->emitOpError("invalid 3D material channel ") << name << ", expected string";
    }
    for (llvm::StringRef name : {
          "vertex-metalness-channel", "vertex-roughness-channel",
          "vertex-occlusion-channel", "vertex-specular-channel",
          "vertex-normal-channel", "vertex-clearcoat-channel",
          "vertex-clearcoat-roughness-channel", "vertex-clearcoat-normal-channel",
          "vertex-transmission-channel", "vertex-thickness-channel"}) {
      if (auto field = recordFieldType(records, enums, material, name);
          field && *field != "string")
        return op->emitOpError("invalid 3D vertex mask channel ") << name << ", expected string";
    }
    for (llvm::StringRef name : {"base-item", "specular-reflection-item", "base-color-map", "opacity-map", "height-map", "iridescence-map", "iridescence-thickness-map",
                               "sheen-color-map", "sheen-roughness-map", "diffuse-transmission-map",
                               "diffuse-transmission-color-map", "metallic-roughness-map", "metalness-map",
                               "roughness-map", "glossiness-map",
                               "emissive-map", "occlusion-map", "normal-map",
                               "clearcoat-map", "clearcoat-roughness-map",
                               "clearcoat-normal-map", "transmission-map",
                               "specular-map", "specular-color-map", "specular-reflection-map", "thickness-map", "anisotropy-map"}) {
    auto texture = recordFieldType(records, enums, material, name);
    bool itemSource = name == "base-item" || name == "specular-reflection-item";
    if (!texture || *texture == "string" || (!itemSource && *texture == "texturedata2d"))
      continue;
    auto schema = records.find(*texture);
    if (schema == records.end() || enums.contains(*texture))
      return op->emitOpError("3D material map requires a texture key, texturedata2d or sampler record");
    auto data = recordFieldType(records, enums, *texture, "data");
    if (data && (*data != "texturedata2d" || itemSource))
      return op->emitOpError("invalid 3D sampler data field, expected texturedata2d on a material map");
    for (const auto &[setting, expected] :
         std::initializer_list<std::pair<llvm::StringRef, llvm::StringRef>>{
             {"source", "string"}, {"wrap-u", "string"}, {"wrap-v", "string"},
             {"min-filter", "string"}, {"mag-filter", "string"}, {"mip-filter", "string"},
             {"max-anisotropy", "int"}, {"uv-set", "int"}, {"uv-scale-u", "float"}, {"uv-scale-v", "float"},
             {"uv-pivot-u", "float"}, {"uv-pivot-v", "float"},
             {"uv-offset-u", "float"}, {"uv-offset-v", "float"}, {"uv-rotation", "float"},
             {"uv-flip-u", "bool"}, {"uv-flip-v", "bool"}}) {
      auto field = recordFieldType(records, enums, *texture, setting);
      if (((setting == "source" && !data) || field) && (!field || *field != expected))
        return op->emitOpError("invalid 3D texture field ") << setting << ", expected " << expected;
    }
  }
  return success();
}

static LogicalResult verifyCollisionShapes(Operation *op, llvm::StringRef shape,
                                           const Records &records, const EnumLayouts &enums) {
  if (!records.contains(shape) || enums.contains(shape))
    return op->emitOpError("3D collision-shapes requires a list of shape records");
  for (const auto &[name, expected] :
       std::initializer_list<std::pair<llvm::StringRef, llvm::StringRef>>{
           {"shape", "string"}, {"mesh", "string"}, {"position", "point3d"}, {"size", "vector3d"},
           {"yaw", "float"}, {"pitch", "float"}, {"roll", "float"}}) {
    auto field = recordFieldType(records, enums, shape, name);
    if ((name == "shape" || field) && (!field || *field != expected))
      return op->emitOpError("invalid 3D collision-shapes field ") << name << ", expected " << expected;
  }
  return success();
}

static LogicalResult verifyPhysicsBodies(Operation *op, Type type, const Records &records,
                                         const EnumLayouts &enums) {
  if (failed(verifySceneRecords(
          op, type, records, enums, "3D body declarations",
          {{"id", "string"}, {"body-kind", "string"}, {"position", "point3d"}},
          {{"rotation", "vector3d"}, {"orientation", "quaternion3d"}, {"collision-layer", "int"},
           {"collision-mask", "int"}, {"linear-axis-lock", "int"}, {"angular-axis-lock", "int"},
           {"mass", "float"}, {"friction", "float"},
           {"restitution", "float"}})))
    return failure();
  auto bodies = dyn_cast<RecordListType>(type);
  if (!bodies)
    return op->emitOpError("expected a body declaration record list");
  auto shapes = recordFieldType(records, enums, bodies.getName(), "shapes");
  if (!shapes || !shapes->starts_with("[") || !shapes->ends_with("]"))
    return op->emitOpError("3D body declarations require a list of shapes");
  return verifyCollisionShapes(op, shapes->drop_front().drop_back(), records, enums);
}

static LogicalResult verifyInstanceData(Operation *op, llvm::StringRef schema, llvm::StringRef field,
                                        const Records &records, const EnumLayouts &enums) {
  if (!records.contains(schema) || enums.contains(schema))
    return op->emitOpError("3D ") << field << " requires a record";
  for (llvm::StringRef channel : {"x", "y", "z", "w"}) {
    auto type = recordFieldType(records, enums, schema, channel);
    if (!type || *type != "float")
      return op->emitOpError("invalid 3D ") << field << " field " << channel << ", expected float";
  }
  return success();
}

static LogicalResult verifyRandomInstanceSettings(Operation *op, llvm::StringRef schema,
                                                   const Records &records, const EnumLayouts &enums) {
  if (!records.contains(schema) || enums.contains(schema))
    return op->emitOpError("3D random-instances requires a record");
  for (const auto &[field, expected] :
       std::initializer_list<std::pair<llvm::StringRef, llvm::StringRef>>{
           {"count", "int"}, {"enabled", "bool"}, {"seed", "int"}, {"position-min", "vector3d"},
           {"position-max", "vector3d"}, {"rotation-min", "vector3d"},
           {"rotation-max", "vector3d"}, {"scale-min", "vector3d"}, {"scale-max", "vector3d"},
           {"proportional-scale", "bool"}, {"color-min", "color"}, {"color-max", "color"},
           {"color-model", "string"}, {"proportional-color", "bool"},
           {"hue-min", "float"}, {"hue-max", "float"},
           {"grid-spacing", "vector3d"}}) {
    auto type = recordFieldType(records, enums, schema, field);
    if ((field == "count" || type) && (!type || *type != expected))
      return op->emitOpError("invalid 3D random-instances field ") << field << ", expected " << expected;
  }
  for (llvm::StringRef field : {"data-min", "data-max"})
    if (auto data = recordFieldType(records, enums, schema, field))
      if (failed(verifyInstanceData(op, *data, field, records, enums)))
        return failure();
  return success();
}

static LogicalResult verifyCameraProjection(Operation *op, llvm::StringRef projection,
                                            const Records &records, const EnumLayouts &enums) {
  if (!records.contains(projection) || enums.contains(projection))
    return op->emitOpError("3D camera-projection requires a matrix record");
  char name[] = "m11";
  for (char row = '1'; row <= '4'; ++row)
    for (char column = '1'; column <= '4'; ++column) {
      name[1] = row;
      name[2] = column;
      if (recordFieldType(records, enums, projection, name) != "float")
        return op->emitOpError("3D camera-projection requires a float field named ") << name;
    }
  return success();
}

static LogicalResult verifyImportedNodeOverrides(Operation *op, llvm::StringRef property,
                                                 llvm::StringRef entry, const Records &records,
                                                 const EnumLayouts &enums) {
  if (!records.contains(entry) || enums.contains(entry))
    return op->emitOpError("3D ") << property << " requires a list of override records";
  using Field = std::pair<llvm::StringRef, llvm::StringRef>;
  const Field camera[] = {
      {"node", "string"}, {"enabled", "bool"}, {"camera-fov", "float"},
      {"camera-fov-axis", "string"}, {"camera-width", "float"}, {"camera-height", "float"},
      {"camera-aspect-ratio", "float"}, {"camera-near", "float"}, {"camera-far", "float"},
      {"camera-reverse-depth", "bool"},
      {"camera-frustum-culling", "bool"},
  };
  const Field light[] = {
      {"node", "string"}, {"enabled", "bool"}, {"intensity-multiplier", "float"},
      {"tint", "color"}, {"casts-shadow", "bool"},
      {"constant-fade", "float"}, {"linear-fade", "float"}, {"quadratic-fade", "float"},
  };
  const auto fields = property == "imported-camera-overrides"
      ? llvm::ArrayRef<Field>(camera) : llvm::ArrayRef<Field>(light);
  for (const auto &[name, expected] : fields) {
    auto field = recordFieldType(records, enums, entry, name);
    if ((name == "node" || field) && field != expected)
      return op->emitOpError("3D ") << property << " requires a " << expected << " field named " << name;
  }
  return success();
}

static LogicalResult verifySceneModel(Operation *op, Type type, const Records &records,
                                      const EnumLayouts &enums) {
  if (failed(verifySceneRecords(
      op, type, records, enums, "3D model",
      {{"id", "string"}, {"x", "float"}, {"y", "float"}, {"z", "float"},
       {"scale-x", "float"}, {"scale-y", "float"}, {"scale-z", "float"}, {"yaw", "float"},
       {"pitch", "float"}, {"roll", "float"}, {"color", "color"}},
      {{"mesh", "string"}, {"mesh-asset", "meshasset3d"}, {"casts-shadow", "bool"}, {"receives-shadow", "bool"}, {"receives-reflections", "bool"},
       {"casts-reflections", "bool"}, {"parent", "string"}, {"parent-node", "string"}, {"layers", "int"},
       {"physics-body", "string"}, {"visible", "bool"}, {"opacity", "float"}, {"depth-bias", "float"},
       {"motion-vector-enabled", "bool"}, {"motion-vector-scale", "float"},
       {"model-blend-mode", "string"}, {"model-blend-order", "string"},
       {"model-blend-end-node", "string"}, {"model-blend-activation-node", "string"},
       {"model-blend-activation-speed", "float"},
       {"model-blend-time", "float"}, {"model-blend-duration", "float"},
       {"model-blend-stagger", "float"}, {"model-blend-arrival", "float"},
       {"model-blend-origin", "point3d"}, {"model-blend-offset", "vector3d"},
       {"model-blend-orientation", "quaternion3d"}, {"model-blend-scale", "vector3d"},
       {"model-blend-velocity", "vector3d"}, {"model-blend-spread", "vector3d"},
       {"model-blend-gravity", "vector3d"}, {"model-blend-spin", "vector3d"},
       {"model-blend-axis", "vector3d"}, {"model-blend-seed", "int"},
       {"instancing-lod-min", "float"}, {"instancing-lod-max", "float"},
       {"instancing-lod-factor", "float"},
       {"lod-switch", "bool"}, {"lod-camera", "string"}, {"lod-fade-distance", "float"},
       {"lod-of", "string"}, {"lod-max-size", "length"},
       {"lod-min-distance", "float"}, {"lod-bias", "float"},
       {"camera-lod-bias", "float"}, {"pickable", "bool"}, {"collidable", "bool"}, {"trigger", "bool"}, {"pivot-x", "float"}, {"pivot-y", "float"}, {"pivot-z", "float"},
       {"camera-kind", "string"}, {"camera-fov", "float"}, {"camera-height", "float"}, {"camera-width", "float"},
       {"camera-fov-axis", "string"},
       {"camera-near", "float"}, {"camera-far", "float"}, {"camera-look-at", "string"},
       {"camera-look-at-point", "point3d"}, {"camera-up", "vector3d"},
       {"look-at", "string"}, {"look-at-point", "point3d"}, {"look-at-up", "vector3d"},
       {"camera-clip-normal", "vector3d"}, {"camera-clip-space", "string"},
       {"camera-reverse-depth", "bool"}, {"camera-frustum-culling", "bool"},
       {"camera-left", "float"}, {"camera-right", "float"},
       {"camera-bottom", "float"}, {"camera-top", "float"},
       {"material-variant", "string"}, {"instance-of", "string"}, {"instance-template", "bool"},
       {"instance-root", "string"}, {"instance-table", "instancetable3d"}, {"instance-start-index", "int"}, {"instance-count-override", "int"},
       {"instance-has-transparency", "bool"},
       {"instance-depth-sorting", "bool"},
       {"instance-shadow-bounds-min", "vector3d"}, {"instance-shadow-bounds-max", "vector3d"},
       {"orientation", "quaternion3d"},
       {"animation", "string"}, {"animation-time", "float"}, {"animation-loop", "bool"},
       {"animation-to", "string"}, {"animation-to-time", "float"},
       {"animation-to-loop", "bool"}, {"animation-blend", "float"},
       {"bake-role", "string"}, {"lightmap-size", "int"}, {"lightmap-texels-per-unit", "float"},
       {"lightmap", "image"}, {"lightmap-mode", "string"}, {"lightmap-intensity", "float"},
       {"lightmap-u", "float"}, {"lightmap-v", "float"}, {"lightmap-width", "float"},
       {"lightmap-height", "float"}})))
    return failure();
  if (auto model = dyn_cast<RecordListType>(type))
    if (auto weights = recordFieldType(records, enums, model.getName(), "morph-weights")) {
      auto schema = records.find(*weights);
      if (schema == records.end() || enums.contains(*weights) ||
          !llvm::all_of(schema->second, [](const auto &field) { return field.second == "float"; }))
        return op->emitOpError("3D model requires a morph-weights record with float fields");
    }
  if (auto model = dyn_cast<RecordListType>(type)) {
    if (auto projection = recordFieldType(records, enums, model.getName(), "camera-projection");
        projection && failed(verifyCameraProjection(op, *projection, records, enums)))
      return failure();
    if (auto data = recordFieldType(records, enums, model.getName(), "instance-data"))
      if (failed(verifyInstanceData(op, *data, "instance-data", records, enums)))
        return failure();
    if (auto random = recordFieldType(records, enums, model.getName(), "random-instances"))
      if (failed(verifyRandomInstanceSettings(op, *random, records, enums)))
        return failure();
    if (auto layers = recordFieldType(records, enums, model.getName(), "animation-layers")) {
      auto layer = recordListElement(*layers);
      if (!layer || !records.contains(*layer) || enums.contains(*layer))
        return op->emitOpError("3D animation-layers requires a list of layer records");
      for (const auto &[name, expected] :
           std::initializer_list<std::pair<llvm::StringRef, llvm::StringRef>>{
               {"clip", "string"}, {"time", "float"}, {"looping", "bool"}, {"weight", "float"},
               {"root-node", "string"}, {"mode", "string"}}) {
        auto field = recordFieldType(records, enums, *layer, name);
        if ((name == "clip" || field) && field != expected)
          return op->emitOpError("3D animation-layers requires a ") << expected << " field named " << name;
      }
    }
    if (auto overrides = recordFieldType(records, enums, model.getName(), "animation-node-overrides")) {
      auto entry = recordListElement(*overrides);
      if (!entry || !records.contains(*entry) || enums.contains(*entry))
        return op->emitOpError("3D animation-node-overrides requires a list of node records");
      for (const auto &[name, expected] :
           std::initializer_list<std::pair<llvm::StringRef, llvm::StringRef>>{
               {"node", "string"}, {"translation", "vector3d"}, {"rotation", "quaternion3d"},
               {"scale", "vector3d"}, {"weight", "float"}}) {
        auto field = recordFieldType(records, enums, *entry, name);
        if ((name == "node" || field) && field != expected)
          return op->emitOpError("3D animation-node-overrides requires a ") << expected << " field named " << name;
      }
    }
    for (llvm::StringRef name : {"imported-camera-overrides", "imported-light-overrides"})
      if (auto overrides = recordFieldType(records, enums, model.getName(), name);
          overrides && failed(verifyImportedNodeOverrides(
                           op, name, recordListElement(*overrides).value_or(""), records, enums)))
        return failure();
    auto collisionShapes = recordFieldType(records, enums, model.getName(), "collision-shapes");
    if (collisionShapes) {
      auto shape = recordListElement(*collisionShapes);
      if (!shape)
        return op->emitOpError("3D collision-shapes requires a list of shape records");
      if (failed(verifyCollisionShapes(op, *shape, records, enums)))
        return failure();
    }
    auto skinJoints = recordFieldType(records, enums, model.getName(), "skin-joints");
    if (skinJoints) {
      auto joint = recordListElement(*skinJoints);
      if (!joint)
        return op->emitOpError("3D skin-joints requires a list of joint records");
      if (failed(verifySceneRecordFields(op, *joint, records, enums, "3D skin-joints",
                                         {{"node", "string"}}, {})))
        return failure();
      if (auto matrix = recordFieldType(records, enums, *joint, "inverse-bind")) {
        if (!records.contains(*matrix) || enums.contains(*matrix))
          return op->emitOpError("3D inverse-bind requires a matrix record");
        char name[] = "m11";
        for (char row = '1'; row <= '4'; ++row)
          for (char column = '1'; column <= '4'; ++column) {
            name[1] = row;
            name[2] = column;
            if (recordFieldType(records, enums, *matrix, name) != "float")
              return op->emitOpError("3D inverse-bind requires a float field named ") << name;
          }
      }
    }
    bool weightedGeometry = false;
    bool tangentMorph = false;
    bool binormalMorph = false;
    if (auto geometry = recordFieldType(records, enums, model.getName(), "geometry")) {
      if (!records.contains(*geometry) || enums.contains(*geometry))
        return op->emitOpError("3D model requires geometry to be a record");
      if (auto weights = recordFieldType(records, enums, *geometry, "skin-weights")) {
        if (!skinJoints || !recordFieldType(records, enums, *geometry, "vertices"))
          return op->emitOpError("3D skin-weights requires vertices and skin-joints");
        auto weight = recordListElement(*weights);
        if (!weight)
          return op->emitOpError("3D skin-weights requires a list of weight records");
        if (failed(verifySceneRecordFields(op, *weight, records, enums, "3D skin-weights",
                                           {{"vertex", "int"}, {"joint", "int"}, {"weight", "float"}}, {})))
          return failure();
        weightedGeometry = true;
      }
      if (auto deltas = recordFieldType(records, enums, *geometry, "morph-deltas")) {
        if (!recordFieldType(records, enums, *geometry, "vertices"))
          return op->emitOpError("3D morph-deltas requires geometry.vertices");
        auto delta = recordListElement(*deltas);
        if (!delta)
          return op->emitOpError("3D morph-deltas requires a list of delta records");
        if (failed(verifySceneRecordFields(
                op, *delta, records, enums, "3D morph-deltas",
                {{"target", "string"}, {"vertex", "int"}},
                {{"position", "vector3d"}, {"normal", "vector3d"}, {"tangent", "vector3d"},
                 {"binormal", "vector3d"}, {"u", "float"}, {"v", "float"}, {"u1", "float"}, {"v1", "float"},
                 {"color-r", "float"}, {"color-g", "float"}, {"color-b", "float"}, {"color-a", "float"}})))
          return failure();
        tangentMorph = recordFieldType(records, enums, *delta, "tangent").has_value();
        binormalMorph = recordFieldType(records, enums, *delta, "binormal").has_value();
      }
      if (auto topology = recordFieldType(records, enums, *geometry, "topology")) {
        if (*topology != "string")
          return op->emitOpError("3D geometry topology requires string");
        if (!recordFieldType(records, enums, *geometry, "vertices"))
          return op->emitOpError("3D geometry topology requires vertices");
      }
      if (auto vertices = recordFieldType(records, enums, *geometry, "vertices")) {
        if (recordFieldType(records, enums, *geometry, "shape"))
          return op->emitOpError("3D geometry cannot declare both shape and vertices");
        auto vertex = recordListElement(*vertices);
        if (!vertex || !records.contains(*vertex) || enums.contains(*vertex))
          return op->emitOpError("3D geometry requires vertices to be a list of vertex records");
        for (const auto &[name, expected] :
             std::initializer_list<std::pair<llvm::StringRef, llvm::StringRef>>{
                 {"position", "point3d"}, {"normal", "vector3d"},
                 {"tangent", "vector3d"}, {"tangent-sign", "float"},
                 {"u", "float"}, {"v", "float"}, {"u1", "float"}, {"v1", "float"}, {"color", "color"}}) {
          auto field = recordFieldType(records, enums, *vertex, name);
          if ((name == "position" || field) && (!field || *field != expected))
            return op->emitOpError("invalid 3D vertex field ") << name << ", expected " << expected;
        }
        if (!recordFieldType(records, enums, *vertex, "tangent")) {
          if (tangentMorph)
            return op->emitOpError("3D morph-deltas tangent requires a vertex tangent");
          if (binormalMorph)
            return op->emitOpError("3D morph-deltas binormal requires a vertex tangent");
          if (recordFieldType(records, enums, *vertex, "tangent-sign"))
            return op->emitOpError("3D tangent-sign requires a vertex tangent");
        }
        if (auto indices = recordFieldType(records, enums, *geometry, "indices"); indices && *indices != "[int]")
          return op->emitOpError("3D geometry indices require [int]");
        if (auto subsets = recordFieldType(records, enums, *geometry, "subsets")) {
          auto subset = recordListElement(*subsets);
          if (!subset || !records.contains(*subset) || enums.contains(*subset))
            return op->emitOpError("3D geometry requires subsets to be a list of subset records");
          for (const auto &[name, expected] :
               std::initializer_list<std::pair<llvm::StringRef, llvm::StringRef>>{
                   {"offset", "int"}, {"count", "int"}, {"name", "string"}}) {
            auto field = recordFieldType(records, enums, *subset, name);
            if (!field || *field != expected)
              return op->emitOpError("invalid 3D subset field ") << name << ", expected " << expected;
          }
        }
      } else {
        if (recordFieldType(records, enums, *geometry, "subsets"))
          return op->emitOpError("3D geometry requires vertices when declaring subsets");
        for (const auto &[name, expected] :
             std::initializer_list<std::pair<llvm::StringRef, llvm::StringRef>>{
                 {"shape", "string"}, {"width", "float"}, {"height", "float"},
                 {"depth", "float"}, {"radius", "float"}, {"top-radius", "float"},
                 {"tube-radius", "float"}, {"segments", "int"}, {"rings", "int"},
                 {"capped", "bool"}, {"axis-lines", "bool"}, {"grid-xy", "bool"},
                 {"grid-xz", "bool"}, {"grid-yz", "bool"}, {"text", "string"},
                 {"font", "Font"}, {"text-scale", "float"}, {"path", "string"},
                 {"path-scale", "float"}, {"even-odd", "bool"}, {"asynchronous", "bool"}}) {
          auto field = recordFieldType(records, enums, *geometry, name);
          if ((name == "shape" || field) && (!field || *field != expected))
            return op->emitOpError("invalid 3D geometry field ") << name << ", expected " << expected;
        }
      }
    } else if (!recordFieldType(records, enums, model.getName(), "mesh") &&
               !recordFieldType(records, enums, model.getName(), "mesh-asset") &&
               !collisionShapes) {
      return op->emitOpError("3D model requires mesh, mesh-asset, a geometry record, or a collision-shapes list");
    }
    if (skinJoints && !weightedGeometry && !recordFieldType(records, enums, model.getName(), "instance-of"))
      return op->emitOpError("3D skin-joints requires geometry.skin-weights or instance-of");
    if (auto material = recordFieldType(records, enums, model.getName(), "material"))
      if (*material != "meshmaterial3d" && failed(verifySceneMaterial(op, *material, records, enums)))
        return failure();
    if (auto palette = recordFieldType(records, enums, model.getName(), "material-slots")) {
      auto schema = records.find(*palette);
      if (schema == records.end() || enums.contains(*palette))
        return op->emitOpError("3D material-slots requires a record of material bindings");
      for (const auto &[name, material] : schema->second) {
        if (material == "meshmaterial3d")
          continue;
        if (failed(verifySceneMaterial(op, material, records, enums)))
          return failure();
        if (auto slot = recordFieldType(records, enums, material, "slot"); slot && *slot != "string")
          return op->emitOpError("3D material slot requires a string selector for ") << name;
      }
    }
  }
  return success();
}

static LogicalResult verifySceneLightRecord(Operation *op, llvm::StringRef record,
                                            const Records &records, const EnumLayouts &enums,
                                            llvm::StringRef subject) {
  return verifySceneRecordFields(
      op, record, records, enums, subject,
      {{"kind", "string"}, {"x", "float"}, {"y", "float"}, {"z", "float"}, {"yaw", "float"},
       {"elevation", "float"}, {"intensity", "float"}, {"color", "color"}, {"range", "float"},
       {"inner-angle", "float"}, {"outer-angle", "float"}},
      {{"ambient-color", "color"}, {"casts-shadow", "bool"}, {"parent", "string"}, {"visible", "bool"}, {"layers", "int"},
       {"constant-fade", "float"}, {"linear-fade", "float"}, {"quadratic-fade", "float"},
       {"shadow-filter", "string"}, {"shadow-sampling", "string"}, {"shadow-strength", "float"}, {"shadow-radius", "float"},
       {"shadow-world-radius", "float"}, {"shadow-bias", "float"}, {"shadow-map-far", "float"}, {"shadow-map-size", "int"}, {"shadow-map-precision", "string"},
       {"shadow-cascades", "int"},
       {"shadow-split-1", "float"}, {"shadow-split-2", "float"}, {"shadow-split-3", "float"},
       {"shadow-split-balance", "float"}, {"shadow-cascade-blend", "float"},
       {"shadow-lock-texels", "bool"}, {"bake-mode", "string"}, {"scope", "string"}});
}

static LogicalResult verifySceneLights(BindOp lights, const Records &records,
                                       const EnumLayouts &enums) {
  if (auto recordsType = dyn_cast<RecordListType>(lights.getInput().getType()))
    return verifySceneLightRecord(lights, recordsType.getName(), records, enums, "3D lights");
  return success();
}

static LogicalResult verifyParticleInstanceModels(BindOp models, const Records &records,
                                                  const EnumLayouts &enums) {
  return verifySceneRecords(models, models.getInput().getType(), records, enums,
                            "3D particle instance models",
                            {{"emitter", "string"}, {"model", "scenemodel3d"}}, {});
}

static LogicalResult verifyParticleEmitters(BindOp emitters, const Records &records,
                                            const EnumLayouts &enums) {
  if (failed(verifySceneRecords(
      emitters, emitters.getInput().getType(), records, enums, "3D particle emitters",
      {{"position", "point3d"}, {"color", "color"}, {"size", "float"}, {"lifetime", "float"}},
      {{"parent", "string"}, {"parent-node", "string"}, {"particle-group", "string"},
       {"emitter-id", "string"}, {"follow-emitter", "string"}, {"follow-burst-at", "string"},
       {"lifetime-variation", "float"}, {"reversed", "bool"}, {"size-variation", "float"}, {"end-size-variation", "float"},
       {"emission-loop", "bool"}, {"end-size", "float"}, {"start-time", "float"}, {"rate", "float"},
       {"max-particles", "int"},
       {"velocity", "vector3d"}, {"velocity-spread", "vector3d"},
       {"gravity", "vector3d"}, {"fade-in", "float"}, {"fade-out", "float"},
       {"fade-in-effect", "string"}, {"fade-out-effect", "string"}, {"unified-color-variation", "bool"},
       {"intensity", "float"}, {"seed", "int"}, {"layers", "int"}, {"enabled", "bool"},
       {"sprite", "image"}, {"sprite-frames", "int"}, {"sprite-frame", "int"},
       {"sprite-columns", "int"}, {"sprite-rows", "int"}, {"sprite-first-frame", "int"},
       {"sprite-duration", "float"}, {"sprite-duration-variation", "float"},
       {"sprite-playback", "string"}, {"sprite-interpolate", "bool"},
       {"sprite-random-start", "bool"}, {"sprite-billboard", "bool"}, {"color-table", "image"},
       {"sprite-offset-x", "float"}, {"sprite-offset-y", "float"},
       {"particle-blend-mode", "string"}, {"particle-sort-mode", "string"},
       {"depth-bias", "float"}, {"depth-fade-distance", "float"},
       {"depth-collision-radius", "float"}, {"depth-restitution", "float"},
       {"depth-friction", "float"}, {"depth-bounces", "int"},
       {"smoke-density", "float"}, {"light-anisotropy", "float"},
       {"emitter-shape", "string"},
       {"emitter-point-source", "string"}, {"emitter-point-randomize", "bool"}, {"emitter-point-scale", "vector3d"},
       {"emitter-scene-root", "string"}, {"emitter-scene-exclude", "[string]"},
       {"emitter-scene-center", "point3d"}, {"emitter-scene-extents", "vector3d"},
       {"emitter-mesh", "string"}, {"emitter-mesh-scale", "vector3d"},
       {"emitter-extents", "vector3d"}, {"emitter-fill", "bool"}, {"emitter-yaw", "float"},
       {"emitter-pitch", "float"}, {"emitter-roll", "float"}, {"velocity-mode", "string"},
       {"velocity-cone-angle", "float"}, {"velocity-target", "point3d"},
       {"velocity-target-spread", "vector3d"}, {"velocity-target-normalized", "bool"},
       {"velocity-target-magnitude", "float"}, {"velocity-speed-variation", "float"},
       {"trail-segments", "int"}, {"trail-duration", "float"}, {"trail-end-scale", "float"},
       {"trail-fade", "float"}, {"trail-eol-fade", "float"},
       {"trail-length", "float"}, {"trail-length-variation", "float"},
       {"trail-length-delta-min", "float"}, {"trail-scale-multiplier", "float"},
       {"trail-alpha-fade", "float"},
       {"trail-texcoord-mode", "string"}, {"trail-texcoord-multiplier", "float"},
       {"particle-instances-only", "bool"}, {"particle-model", "string"}, {"particle-model-scene", "scenemodel3d"},
       {"particle-align-mode", "string"},
       {"particle-align-target", "point3d"}, {"particle-rotation", "vector3d"},
       {"particle-rotation-variation", "vector3d"}, {"particle-angular-velocity", "vector3d"},
       {"particle-angular-velocity-variation", "vector3d"},
       {"particle-casts-shadow", "bool"}, {"particle-receives-shadow", "bool"},
       {"particle-casts-reflections", "bool"}})))
    return failure();
  if (auto list = dyn_cast<RecordListType>(emitters.getInput().getType())) {
    if (auto lights = recordFieldType(records, enums, list.getName(), "particle-lights")) {
      auto light = recordListElement(*lights);
      if (!light || !records.contains(*light) || enums.contains(*light))
        return emitters.emitOpError("3D particle-lights requires a list of light records");
      if (failed(verifySceneLightRecord(emitters, *light, records, enums, "3D particle-lights")))
        return failure();
    }
    if (auto variation = recordFieldType(records, enums, list.getName(), "color-variation")) {
      if (!records.contains(*variation) || enums.contains(*variation))
        return emitters.emitOpError("3D particle color-variation requires an RGBA record");
      for (llvm::StringRef channel : {"red", "green", "blue", "alpha"}) {
        auto field = recordFieldType(records, enums, *variation, channel);
        if (field && field != "float")
          return emitters.emitOpError("3D particle color-variation requires a float field named ") << channel;
      }
    }
    if (auto bursts = recordFieldType(records, enums, list.getName(), "bursts")) {
      auto event = recordListElement(*bursts);
      if (!event || !records.contains(*event) || enums.contains(*event))
        return emitters.emitOpError("3D bursts requires a list of emission event records");
      if (recordFieldType(records, enums, *event, "orientation") &&
          !recordFieldType(records, enums, *event, "position"))
        return emitters.emitOpError("3D burst orientation requires a world position");
      for (const auto &[name, expected] :
           std::initializer_list<std::pair<llvm::StringRef, llvm::StringRef>>{
               {"time", "float"}, {"count", "int"}, {"duration", "float"},
               {"count-variation", "int"}, {"enabled", "bool"}, {"position", "point3d"},
               {"orientation", "quaternion3d"}, {"seed", "int"}}) {
        auto field = recordFieldType(records, enums, *event, name);
        if ((name == "time" || name == "count" || field) && field != expected)
          return emitters.emitOpError("3D bursts requires a ") << expected << " field named " << name;
      }
    }
    if (auto track = recordFieldType(records, enums, list.getName(), "emission-track")) {
      auto key = recordListElement(*track);
      if (!key || !records.contains(*key) || enums.contains(*key))
        return emitters.emitOpError("3D emission-track requires a list of keyframe records");
      for (const auto &[name, expected] :
           std::initializer_list<std::pair<llvm::StringRef, llvm::StringRef>>{
               {"time", "float"}, {"position", "point3d"}, {"orientation", "quaternion3d"}}) {
        auto field = recordFieldType(records, enums, *key, name);
        if ((name != "orientation" || field) && field != expected)
          return emitters.emitOpError("3D emission-track requires a ") << expected << " field named " << name;
      }
    }
    if (auto animation = recordFieldType(records, enums, list.getName(), "emission-animation")) {
      if (!records.contains(*animation) || enums.contains(*animation))
        return emitters.emitOpError("3D emission-animation requires a record");
      if (!recordFieldType(records, enums, *animation, "mesh") &&
          !recordFieldType(records, enums, *animation, "mesh-asset"))
        return emitters.emitOpError("3D emission-animation requires mesh or mesh-asset");
      for (const auto &[name, expected] :
           std::initializer_list<std::pair<llvm::StringRef, llvm::StringRef>>{
               {"mesh", "string"}, {"mesh-asset", "meshasset3d"}, {"node", "string"}, {"clip", "string"},
               {"sample-rate", "float"}, {"position", "point3d"}, {"orientation", "quaternion3d"}, {"scale", "vector3d"}}) {
        auto field = recordFieldType(records, enums, *animation, name);
        if ((name == "node" || name == "clip" || field) && field != expected)
          return emitters.emitOpError("3D emission-animation requires a ") << expected << " field named " << name;
      }
    }
  }
  return success();
}

static LogicalResult verifyParticleAffectors(BindOp affectors, const Records &records,
                                             const EnumLayouts &enums) {
  return verifySceneRecords(
      affectors, affectors.getInput().getType(), records, enums, "3D particle affectors",
      {{"affector-kind", "string"}},
      {{"parent", "string"}, {"parent-node", "string"}, {"particle-group", "string"},
       {"position", "point3d"}, {"position-variation", "vector3d"}, {"direction", "vector3d"},
       {"attractor-shape", "string"}, {"attractor-extents", "vector3d"}, {"attractor-fill", "bool"},
       {"attractor-yaw", "float"}, {"attractor-pitch", "float"}, {"attractor-roll", "float"},
       {"attractor-point-source", "string"}, {"attractor-point-randomize", "bool"}, {"attractor-point-scale", "vector3d"},
       {"attractor-scene-root", "string"}, {"attractor-scene-exclude", "[string]"},
       {"attractor-scene-center", "point3d"}, {"attractor-scene-extents", "vector3d"},
       {"attractor-mesh", "string"}, {"attractor-mesh-scale", "vector3d"}, {"attractor-samples", "int"},
       {"duration", "float"}, {"duration-variation", "float"}, {"start-age", "float"},
       {"hide-at-end", "bool"}, {"radius", "float"}, {"outer-radius", "float"}, {"strength", "float"},
       {"angular-speed", "float"}, {"global-amount", "vector3d"}, {"global-pace", "vector3d"},
       {"global-pace-start", "vector3d"}, {"unique-amount", "vector3d"}, {"unique-pace", "vector3d"},
       {"unique-amount-variation", "float"}, {"unique-pace-variation", "float"},
       {"fade-in-duration", "float"}, {"fade-out-duration", "float"}, {"min-size", "float"},
       {"max-size", "float"}, {"scale-mode", "string"}, {"scale-easing", "string"},
       {"seed", "int"}, {"layers", "int"}, {"enabled", "bool"}});
}

static LogicalResult verifySectionPlanes(BindOp planes, const Records &records,
                                         const EnumLayouts &enums) {
  return verifySceneRecords(
      planes, planes.getInput().getType(), records, enums, "3D section planes",
      {{"point", "point3d"}, {"normal", "vector3d"}}, {{"cap-color", "color"}});
}

static LogicalResult verifyFogVolumes(BindOp volumes, const Records &records,
                                      const EnumLayouts &enums) {
  return verifySceneRecords(
      volumes, volumes.getInput().getType(), records, enums, "3D fog volumes",
      {{"position", "point3d"}, {"size", "vector3d"}, {"density", "float"}, {"color", "color"}},
      {{"parent", "string"}, {"parent-node", "string"}, {"fog-shape", "string"},
       {"visible", "bool"}, {"layers", "int"},
       {"yaw", "float"}, {"pitch", "float"}, {"roll", "float"},
       {"fog-height-enabled", "bool"}, {"fog-height-start", "float"}, {"fog-height-end", "float"},
       {"fog-noise-amount", "float"}, {"fog-noise-scale", "float"}, {"fog-noise-offset", "vector3d"}});
}

static LogicalResult verifySceneReflections(BindOp probes, const Records &records,
                                            const EnumLayouts &enums) {
  return verifySceneRecords(
      probes, probes.getInput().getType(), records, enums, "3D reflection probes",
      {{"position", "point3d"}, {"box-size", "vector3d"}},
      {{"clear-color", "color"}, {"capture-skybox", "bool"}, {"capture-sections", "bool"},
       {"parent", "string"}, {"parent-node", "string"}, {"source", "string"}, {"texture", "string"},
       {"capture-size", "int"}, {"capture-revision", "int"}, {"refresh-mode", "string"},
       {"time-slicing", "string"},
       {"box-offset", "vector3d"}, {"visible", "bool"}, {"yaw", "float"},
       {"pitch", "float"}, {"roll", "float"},
       {"intensity", "float"}, {"parallax-correction", "bool"}, {"layers", "int"},
       {"debug-view", "bool"}});
}

static LogicalResult verifySceneEffectRows(Operation *op, llvm::StringRef record,
                                           const Records &records, const EnumLayouts &enums);

static LogicalResult verifyCaptureTargetBlend(Operation *op, llvm::StringRef blend,
    const Records &records, const EnumLayouts &enums) {
    for (const auto &[field, expected] :
         std::initializer_list<std::pair<llvm::StringRef, llvm::StringRef>>{
             {"enabled", "bool"}, {"blend-enabled", "bool"}, {"write-mask", "int"},
             {"constant", "color"}, {"source-color", "string"}, {"destination-color", "string"},
             {"source-alpha", "string"}, {"destination-alpha", "string"},
             {"color-operation", "string"}, {"alpha-operation", "string"}})
      if (auto actual = recordFieldType(records, enums, blend, field);
          actual && *actual != expected)
        return op->emitOpError() << "3D capture target-blend state requires a "
                                      << expected << " field named " << field;
  return success();
}

static LogicalResult verifyCapturePipelineState(Operation *op,
    std::optional<llvm::StringRef> state, const Records &records,
    const EnumLayouts &enums, bool sharedProjection) {
  if (!state)
    return success();
  if (records.find(*state) == records.end() || enums.contains(*state))
    return op->emitOpError("3D scene captures requires a record field named pipeline-state");
  for (const auto &[field, expected] :
       std::initializer_list<std::pair<llvm::StringRef, llvm::StringRef>>{
           {"enabled", "bool"}, {"depth-test", "bool"}, {"depth-write", "bool"},
           {"depth-compare", "string"}, {"cull-mode", "string"}, {"blend-mode", "string"},
           {"color-write", "bool"}, {"polygon-mode", "string"}, {"blend-constant", "color"}})
    if (auto actual = recordFieldType(records, enums, *state, field);
        actual && *actual != expected)
      return op->emitOpError() << "3D capture pipeline state requires a " << expected
                                    << " field named " << field;
  if (auto stencil = recordFieldType(records, enums, *state, "stencil")) {
    if (records.find(*stencil) == records.end() || enums.contains(*stencil))
      return op->emitOpError("3D capture pipeline state requires a record field named stencil");
    for (const auto &[field, expected] :
         std::initializer_list<std::pair<llvm::StringRef, llvm::StringRef>>{
             {"enabled", "bool"}, {"reference", "int"}, {"read-mask", "int"},
             {"write-mask", "int"}, {"compare", "string"}, {"fail", "string"},
             {"depth-fail", "string"}, {"pass", "string"}})
      if (auto actual = recordFieldType(records, enums, *stencil, field);
          actual && *actual != expected)
        return op->emitOpError() << "3D capture stencil state requires a " << expected
                                      << " field named " << field;
  }
  if (auto blend = recordFieldType(records, enums, *state, "target-blend")) {
    if (!records.contains(*blend) || enums.contains(*blend))
      return op->emitOpError("3D capture pipeline state requires a record field named target-blend");
    if (failed(verifyCaptureTargetBlend(op, *blend, records, enums)))
      return failure();
  }
  if (auto targets = recordFieldType(records, enums, *state, "target-blends")) {
    if (!targets->consume_front("[") || !targets->consume_back("]") ||
        !records.contains(*targets) || enums.contains(*targets))
      return op->emitOpError("3D capture target-blends requires a record list");
    if (recordFieldType(records, enums, *targets, "attachment") != "string")
      return op->emitOpError("3D capture target-blends requires a string field named attachment");
    if (recordFieldType(records, enums, *targets, "constant"))
      return op->emitOpError("3D capture target-blends uses a shared pipeline blend-constant");
    if (failed(verifyCaptureTargetBlend(op, *targets, records, enums)))
      return failure();
  }
  if (sharedProjection &&
      (recordFieldType(records, enums, *state, "viewport") ||
       recordFieldType(records, enums, *state, "scissor")))
    return op->emitOpError("3D capture subpasses use the parent viewport and scissor");
  for (llvm::StringRef region : {"viewport", "scissor"})
    if (auto rect = recordFieldType(records, enums, *state, region)) {
      if (records.find(*rect) == records.end() || enums.contains(*rect))
        return op->emitOpError() << "3D capture pipeline state requires a record field named " << region;
      for (llvm::StringRef field : {"x", "y", "width", "height"})
        if (recordFieldType(records, enums, *rect, field) != "float")
          return op->emitOpError() << "3D capture " << region << " requires a float field named " << field;
      if (auto value = recordFieldType(records, enums, *rect, "enabled"); value && *value != "bool")
        return op->emitOpError() << "3D capture " << region << " requires a bool field named enabled";
    }
  return success();
}

static LogicalResult verifyCaptureModels(Operation *op, llvm::StringRef record,
                                         const Records &records, const EnumLayouts &enums) {
  auto models = recordFieldType(records, enums, record, "models");
  if (!models)
    return success();
  if (!records.contains(*models) || enums.contains(*models))
    return op->emitOpError("3D capture requires a record field named models");
  return verifySceneRecordFields(op, *models, records, enums, "3D capture models", {},
                                 {{"include", "[string]"}, {"exclude", "[string]"},
                                  {"recursive", "bool"}, {"scale", "float"}});
}

static LogicalResult verifyViewportModels(BindOp binding, const Records &records,
                                          const EnumLayouts &enums) {
  auto models = dyn_cast<RecordType>(binding.getInput().getType());
  if (!models || !records.contains(models.getName()) || enums.contains(models.getName()))
    return binding.emitOpError("3D viewport render-models requires a record");
  return verifySceneRecordFields(binding, models.getName(), records, enums,
                                 "3D viewport render-models", {},
                                 {{"include", "[string]"}, {"exclude", "[string]"},
                                  {"recursive", "bool"}});
}

static LogicalResult verifyCaptureShaderConstants(Operation *op, llvm::StringRef record,
                                                   const Records &records, const EnumLayouts &enums) {
  auto constants = recordFieldType(records, enums, record, "shader-constants");
  if (!constants)
    return success();
  if (!constants->consume_front("[") || !constants->consume_back("]") ||
      !records.contains(*constants) || enums.contains(*constants))
    return op->emitOpError("3D capture shader-constants requires a record list");
  if (auto value = recordFieldType(records, enums, *constants, "value");
      value && *value != "int" && *value != "float" && *value != "bool")
    return op->emitOpError("3D capture shader-constants value requires int, float or bool");
  return verifySceneRecordFields(op, *constants, records, enums, "3D capture shader-constants",
                                 {{"name", "string"}}, {{"enabled", "bool"}});
}

static LogicalResult verifyCaptureAugmentInputs(BindOp captures, llvm::StringRef owner,
                                                  const Records &records, const EnumLayouts &enums) {
  auto inputs = recordFieldType(records, enums, owner, "augment-textures");
  if (!inputs)
    return success();
  if (!inputs->consume_front("[") || !inputs->consume_back("]") ||
      !records.contains(*inputs) || enums.contains(*inputs))
    return captures.emitOpError("3D augment-textures requires a record list");
  if (recordFieldType(records, enums, *inputs, "data") != "texturedata2d" &&
      recordFieldType(records, enums, *inputs, "texture") != "string" &&
      recordFieldType(records, enums, *inputs, "item") != "string" &&
      recordFieldType(records, enums, *inputs, "capture") != "string")
    return captures.emitOpError("3D augment-textures requires texturedata2d data or a string texture, item or capture");
  return verifySceneRecordFields(captures, *inputs, records, enums, "3D capture augment texture", {},
      {{"data", "texturedata2d"}, {"texture", "string"}, {"item", "string"},
       {"capture", "string"}, {"attachment", "string"}, {"filter", "string"},
       {"min-filter", "string"}, {"mag-filter", "string"}, {"mip-filter", "string"},
       {"wrap-u", "string"}, {"wrap-v", "string"}, {"wrap-w", "string"},
       {"color-space", "string"}, {"enabled", "bool"}, {"max-anisotropy", "int"}});
}

static LogicalResult verifySceneEffectUniforms(
    Operation *op, llvm::StringRef type, const Records &records, const EnumLayouts &enums,
    llvm::StringRef subject = "3D effect uniforms");

static LogicalResult verifySceneCaptures(BindOp captures, const Records &records,
                                          const EnumLayouts &enums) {
  auto type = captures.getInput().getType();
  if (failed(verifySceneRecords(
          captures, type, records, enums, "3D scene captures", {{"name", "string"}},
          {{"camera", "string"}, {"reflection-plane", "string"}, {"layers", "int"}, {"scale", "float"},
           {"background", "color"}, {"enabled", "bool"}, {"color-source", "string"},
           {"color-format", "string"}, {"material-data-format", "string"},
           {"augment-shader", "string"}, {"augment-parameters", "vector3d"},
           {"combine-attachments", "bool"}, {"render-extensions", "[string]"},
           {"skybox", "bool"}, {"preserve-color", "bool"}, {"preserve-depth-stencil", "bool"},
           {"discard-depth-stencil", "bool"},
           {"multisample-count", "int"},
           {"attachment-reset-revision", "int"},
           {"render-extension-revision", "int"},
           {"depth-source", "string"}, {"depth-clear", "float"}, {"stencil-source", "string"},
           {"stencil-clear", "int"}, {"renderables", "string"}})))
    return failure();
  if (auto list = dyn_cast<RecordListType>(type)) {
    if (auto uniforms = recordFieldType(records, enums, list.getName(), "augment-uniforms");
        uniforms && failed(verifySceneEffectUniforms(
            captures, *uniforms, records, enums, "3D capture augment-uniforms")))
      return failure();
    if (auto outputs = recordFieldType(records, enums, list.getName(), "color-attachments")) {
      if (!outputs->consume_front("[") || !outputs->consume_back("]") ||
          !records.contains(*outputs) || enums.contains(*outputs))
        return captures.emitOpError("3D capture color-attachments requires a record list");
      if (failed(verifySceneRecordFields(captures, *outputs, records, enums,
              "3D capture color attachments", {{"name", "string"}}, {{"format", "string"}, {"main", "bool"}})))
        return failure();
    }
    if (auto effects = recordFieldType(records, enums, list.getName(), "effects")) {
      if (!effects->consume_front("[") || !effects->consume_back("]") ||
          !records.contains(*effects) || enums.contains(*effects))
        return captures.emitOpError("3D capture effects requires a record list");
      if (failed(verifySceneEffectRows(captures, *effects, records, enums)))
        return failure();
    }
    if (auto attachment = recordFieldType(records, enums, list.getName(), "depth-stencil-attachment")) {
      if (!records.contains(*attachment) || enums.contains(*attachment))
        return captures.emitOpError("3D capture depth-stencil-attachment requires a record");
      if (failed(verifySceneRecordFields(captures, *attachment, records, enums,
              "3D capture depth-stencil-attachment", {},
              {{"depth-name", "string"}, {"stencil-name", "string"}, {"format", "string"}})))
        return failure();
    }
    if (auto material = recordFieldType(records, enums, list.getName(), "override-material");
        material && *material != "meshmaterial3d") {
      if (records.find(*material) == records.end() || enums.contains(*material))
        return captures.emitOpError("3D capture override-material requires a material record or meshmaterial3d");
      if (failed(verifySceneMaterial(captures, *material, records, enums)))
        return failure();
    }
    if (failed(verifyCaptureAugmentInputs(captures, list.getName(), records, enums)) ||
        failed(verifyCaptureModels(captures, list.getName(), records, enums)) ||
        failed(verifyCaptureShaderConstants(captures, list.getName(), records, enums)) ||
        failed(verifyCapturePipelineState(captures,
            recordFieldType(records, enums, list.getName(), "pipeline-state"),
            records, enums, false)))
      return failure();
    if (auto passes = recordFieldType(records, enums, list.getName(), "subpasses")) {
      if (!passes->consume_front("[") || !passes->consume_back("]") ||
          !records.contains(*passes) || enums.contains(*passes))
        return captures.emitOpError("3D capture subpasses requires a record list");
      if (auto uniforms = recordFieldType(records, enums, *passes, "augment-uniforms");
          uniforms && failed(verifySceneEffectUniforms(
              captures, *uniforms, records, enums, "3D capture subpass augment-uniforms")))
        return failure();
      if (failed(verifySceneRecordFields(captures, *passes, records, enums,
              "3D capture subpasses", {},
              {{"layers", "int"}, {"renderables", "string"}, {"material-mode", "string"},
               {"augment-shader", "string"}, {"augment-parameters", "vector3d"},
               {"enabled", "bool"}})) ||
          failed(verifyCaptureAugmentInputs(captures, *passes, records, enums)) ||
          failed(verifyCaptureModels(captures, *passes, records, enums)) ||
          failed(verifyCaptureShaderConstants(captures, *passes, records, enums)) ||
          failed(verifyCapturePipelineState(captures,
              recordFieldType(records, enums, *passes, "pipeline-state"), records, enums, true)))
        return failure();
      if (auto material = recordFieldType(records, enums, *passes, "override-material");
          material && *material != "meshmaterial3d") {
        if (!records.contains(*material) || enums.contains(*material))
          return captures.emitOpError("3D capture subpass override-material requires a material record or meshmaterial3d");
        if (failed(verifySceneMaterial(captures, *material, records, enums)))
          return failure();
      }
    }
  }
  return success();
}

static LogicalResult verifySceneEffectUniforms(Operation *op, llvm::StringRef type,
                                               const Records &records, const EnumLayouts &enums,
                                               llvm::StringRef subject) {
  auto schema = records.find(type);
  if (schema == records.end() || enums.contains(type))
    return op->emitOpError() << subject << " require a struct record";
  for (const auto &[field, ty] : schema->second) {
    if (!llvm::StringSwitch<bool>(ty)
             .Cases({"bool", "int", "float", "length", "percent"}, true)
             .Cases({"point2d", "vector2d", "point3d", "vector3d"}, true)
             .Cases({"color", "quaternion3d", "transform2d"}, true)
             .Default(false))
      return op->emitOpError() << subject << " field " << field << " has unsupported type " << ty;
  }
  return success();
}

static LogicalResult verifySceneEffectRows(Operation *effects, llvm::StringRef record,
                                          const Records &records, const EnumLayouts &enums) {
  if (failed(verifySceneRecordFields(
      effects, record, records, enums, "3D effect passes",
      {{"shader", "string"}},
      {{"depth", "bool"}, {"strength", "float"}, {"scale", "float"}, {"parameters", "vector3d"},
       {"input", "string"}, {"output", "string"}, {"history", "bool"}, {"output-format", "string"}})))
    return failure();
  if (auto uniforms = recordFieldType(records, enums, record, "uniforms");
      uniforms && failed(verifySceneEffectUniforms(effects, *uniforms, records, enums)))
    return failure();
  if (auto buffers = recordFieldType(records, enums, record, "buffers")) {
      if (!buffers->consume_front("[") || !buffers->consume_back("]") ||
          (recordFieldType(records, enums, *buffers, "data") != "texturedata2d" &&
           recordFieldType(records, enums, *buffers, "data") != "texturedata3d" &&
           recordFieldType(records, enums, *buffers, "name") != "string" &&
           recordFieldType(records, enums, *buffers, "texture") != "string" &&
           recordFieldType(records, enums, *buffers, "item") != "string" &&
           recordFieldType(records, enums, *buffers, "capture") != "string"))
        return effects->emitOpError("3D effect pass buffers require texturedata2d or texturedata3d data or a string name, texture, item or capture");
      if (auto data = recordFieldType(records, enums, *buffers, "data"); data && *data != "texturedata2d" && *data != "texturedata3d")
        return effects->emitOpError("3D effect pass buffer requires a texturedata2d or texturedata3d field named data");
      for (llvm::StringRef name : {"previous-frame", "enabled"})
        if (auto type = recordFieldType(records, enums, *buffers, name); type && *type != "bool")
          return effects->emitOpError("3D effect pass buffer requires a bool field named ") << name;
      for (llvm::StringRef name : {"name", "texture", "item", "capture", "attachment", "filter", "min-filter", "mag-filter", "mip-filter", "wrap-u", "wrap-v", "wrap-w", "color-space"})
        if (auto type = recordFieldType(records, enums, *buffers, name); type && *type != "string")
          return effects->emitOpError("3D effect pass buffer requires a string field named ") << name;
    }
  return success();
}

static LogicalResult verifySceneEffects(BindOp effects, const Records &records,
                                        const EnumLayouts &enums) {
  if (auto model = dyn_cast<RecordListType>(effects.getInput().getType()))
    return verifySceneEffectRows(effects, model.getName(), records, enums);
  return success();
}

static LogicalResult verifyRecords(ModuleOp module, const Records &records,
                                   const EnumLayouts &enums,
                                   ComboValueTypes &comboValues) {
  auto verified = module.walk([&](Operation *op) -> WalkResult {
    if (failed(verifyEnumOperations(op, enums)))
      return WalkResult::interrupt();
    if (auto batch = dyn_cast<SpatialBatchOp>(op)) {
      auto rows = cast<RecordListType>(batch.getRows().getType());
      if ((batch.getPredicate() != "any" && batch.getPredicate() != "empty") ||
          batch.getValue().contains('.') ||
          recordFieldType(records, enums, rows.getName(), batch.getValue()) != "point3d") {
        op->emitOpError("expected a point3d column and an any or empty predicate");
        return WalkResult::interrupt();
      }
      if (auto shapes = dyn_cast<RecordListType>(batch.getProbe().getType());
          shapes && failed(verifyCollisionShapes(op, shapes.getName(), records, enums)))
        return WalkResult::interrupt();
    }
    if (auto physics = dyn_cast<PhysicsFunctionOp>(op)) {
      auto inputs = physics.getInputs();
      if (physicsUsesShapeList(physics.getValue()) && inputs.size() >= 4) {
        auto shapes = dyn_cast<RecordListType>(inputs[3].getType());
        if (shapes && failed(verifyCollisionShapes(op, shapes.getName(), records, enums)))
          return WalkResult::interrupt();
      }
      auto kind = physics.getValue();
      if (kind == "sight-exposure" && inputs.size() == 9 &&
          failed(verifySceneRecords(op, inputs[5].getType(), records, enums,
              "3D sight samples", {{"position", "point3d"}, {"weight", "float"}}, {})))
        return WalkResult::interrupt();
      if (kind == "apply-buoyancy" && inputs.size() == 8 &&
          failed(verifySceneRecords(op, inputs[7].getType(), records, enums,
              "buoyancy samples", {{"position", "point3d"}, {"height", "float"}, {"volume", "float"}}, {})))
        return WalkResult::interrupt();
      if (kind == "set-force-fields" && inputs.size() == 2 &&
          failed(verifySceneRecords(op, inputs[1].getType(), records, enums,
              "force fields",
              {{"center", "point3d"}, {"size", "vector3d"}, {"rotation", "vector3d"},
               {"radius", "float"}, {"acceleration", "vector3d"}, {"attraction", "float"},
               {"drag", "float"}, {"group-mask", "int"}, {"priority", "int"},
               {"replace-gravity", "bool"}}, {})))
        return WalkResult::interrupt();
      if (kind == "drive-bodies" && inputs.size() == 2 &&
          failed(verifySceneRecords(op, inputs[1].getType(), records, enums,
              "rigid body drive",
              {{"body", "int"}, {"kinematic", "bool"}, {"position", "point3d"},
               {"orientation", "quaternion3d"}}, {})))
        return WalkResult::interrupt();
      if (kind == "restore-motion" && inputs.size() == 2 &&
          failed(verifySceneRecords(op, inputs[1].getType(), records, enums,
              "rigid body motion",
              {{"body", "int"}, {"position", "point3d"}, {"orientation", "quaternion3d"},
               {"velocity", "vector3d"}, {"angular-velocity", "vector3d"}}, {})))
        return WalkResult::interrupt();
      if (physicsSyncsBodies(kind) && inputs.size() >= 2 &&
          failed(verifyPhysicsBodies(op, inputs[1].getType(), records, enums)))
        return WalkResult::interrupt();
      if (physicsSyncsJoints(kind) && inputs.size() >= 3 &&
          failed(verifySceneRecords(op, inputs[2].getType(), records, enums,
              "3D joint declarations",
              {{"id", "string"}, {"joint-kind", "string"}, {"first", "string"},
               {"second", "string"}, {"first-anchor", "point3d"}, {"second-anchor", "point3d"}},
              {{"first-rotation", "vector3d"}, {"second-rotation", "vector3d"},
               {"min", "float"}, {"max", "float"}})))
        return WalkResult::interrupt();
    }
    if (auto track = dyn_cast<GeometryFunctionOp>(op);
        track && track.getValue() == "quaternion-track") {
      if (track.getInputs().size() != 1)
        return WalkResult::interrupt();
      auto keys = dyn_cast<RecordListType>(track.getInputs().front().getType());
      if (!keys || enums.contains(keys.getName())) {
        op->emitOpError("rotation track requires a list of struct records");
        return WalkResult::interrupt();
      }
      if (failed(verifySceneRecords(op, keys, records, enums, "rotation track",
          {{"time", "float"}, {"orientation", "quaternion3d"}}, {})))
        return WalkResult::interrupt();
    }
    if (auto table = dyn_cast<GeometryFunctionOp>(op);
        table && table.getValue() == "prepare-instance-table-3d") {
      if (table.getInputs().size() != 1)
        return WalkResult::interrupt();
      auto rows = dyn_cast<RecordListType>(table.getInputs().front().getType());
      if (!rows || enums.contains(rows.getName())) {
        op->emitOpError("3D instance table requires a list of struct records");
        return WalkResult::interrupt();
      }
      if (failed(verifySceneRecords(op, rows, records, enums, "3D instance table", {},
          {{"position", "point3d"}, {"scale", "vector3d"},
           {"rotation", "vector3d"}, {"orientation", "quaternion3d"}, {"color", "color"},
           {"data-x", "float"}, {"data-y", "float"},
           {"data-z", "float"}, {"data-w", "float"}})))
        return WalkResult::interrupt();
    }
    if (auto repeat = dyn_cast<GeometryFunctionOp>(op);
        repeat && repeat.getValue() == "repeat-rows-3d") {
      if (repeat.getInputs().size() != 2 ||
          failed(verifySceneRecords(op, repeat.getInputs()[1].getType(), records, enums,
             "3D fragment placements", {{"position", "point3d"}},
             {{"scale", "vector3d"}, {"rotation", "vector3d"},
              {"orientation", "quaternion3d"}, {"key", "string"}, {"active", "bool"}})))
        return WalkResult::interrupt();
    }
    if (auto table = dyn_cast<GeometryFunctionOp>(op);
        table && table.getValue() == "random-instance-table-3d") {
      if (table.getInputs().size() != 1)
        return WalkResult::interrupt();
      auto settings = dyn_cast<RecordType>(table.getInputs().front().getType());
      if (!settings || failed(verifyRandomInstanceSettings(op, settings.getName(), records, enums)))
        return WalkResult::interrupt();
    }
    if (auto material = dyn_cast<GeometryFunctionOp>(op);
        material && (material.getValue() == "material-3d" || material.getValue() == "with-material-3d")) {
      if (material.getInputs().empty())
        return WalkResult::interrupt();
      auto fields = dyn_cast<RecordType>(material.getInputs().back().getType());
      if (!fields || failed(verifySceneMaterial(op, fields.getName(), records, enums)))
        return WalkResult::interrupt();
    }
    if (auto picking = dyn_cast<GeometryFunctionOp>(op);
        picking && (picking.getValue() == "scene-node-3d" || picking.getValue() == "bounds-3d" ||
                    picking.getValue() == "subtree-bounds-3d" || picking.getValue() == "prepare-3d" || picking.getValue() == "pick-3d" || picking.getValue() == "pick-camera-3d" ||
                    picking.getValue() == "project-camera-3d" ||
                    picking.getValue() == "unproject-camera-3d" ||
                    picking.getValue() == "map-position-3d" || picking.getValue() == "map-direction-3d" ||
                    picking.getValue() == "map-vector-3d" || picking.getValue() == "node-position-3d" ||
                    picking.getValue() == "node-orientation-3d" || picking.getValue() == "node-scale-3d" ||
                    picking.getValue() == "scene-instance-3d" || picking.getValue() == "scene-instance-camera-3d" ||
                    picking.getValue() == "scene-instance-orbit-3d" ||
                    picking.getValue() == "hit-3d" || picking.getValue() == "hit-camera-3d" ||
                    picking.getValue() == "ray-hit-3d" ||
                    picking.getValue() == "hit-instance-3d" || picking.getValue() == "hit-instance-camera-3d" ||
                    picking.getValue() == "ray-hit-instance-3d" ||
                    picking.getValue() == "hit-row-3d" || picking.getValue() == "hit-row-camera-3d" ||
                    picking.getValue() == "ray-hit-row-3d" || picking.getValue() == "hit-subset-3d" ||
                    picking.getValue() == "hit-subset-camera-3d" || picking.getValue() == "ray-hit-subset-3d" ||
                    picking.getValue() == "pick-in-rect-3d" || picking.getValue() == "pick-in-rect-camera-3d" ||
                    picking.getValue() == "closest-point-3d" || picking.getValue() == "closest-point-on-3d" ||
                    picking.getValue() == "sphere-cast-3d" || picking.getValue() == "sphere-overlap-3d" ||
                    picking.getValue() == "sphere-slide-3d" || picking.getValue() == "sphere-walk-3d" ||
                    picking.getValue() == "capsule-cast-3d" || picking.getValue() == "capsule-supports-3d" ||
                    picking.getValue() == "capsule-overlap-3d" ||
                    picking.getValue() == "capsule-slide-3d" || picking.getValue() == "capsule-walk-3d" ||
                    picking.getValue() == "capsule-trigger-overlap-3d" ||
                    picking.getValue() == "capsule-trigger-crossings-3d" ||
                    picking.getValue() == "capsule-walk-result-3d" ||
                    picking.getValue() == "capsule-walk-with-contacts-3d" ||
                    picking.getValue() == "hit-all-3d" ||
                    picking.getValue() == "hit-all-camera-3d" ||
                    picking.getValue() == "ray-hit-all-3d") &&
        !picking.getInputs().empty() &&
        failed(verifySceneModel(op, picking.getInputs().front().getType(), records, enums)))
      return WalkResult::interrupt();
    if (auto element = dyn_cast<ElementOp>(op);
        element && (isWindow(element.getItemKind()) || element.getItemKind() == ItemKind::SceneView3D))
      for (auto binding : element.getBody().front().getOps<BindOp>())
        if (binding.getName() == "preload-textures" &&
            failed(verifyPreloadTextures(binding, records, enums)))
          return WalkResult::interrupt();
    if (auto camera = dyn_cast<ElementOp>(op); camera && camera.getItemKind() == ItemKind::Camera3D)
      for (auto binding : camera.getBody().front().getOps<BindOp>()) {
        if (binding.getName() != "camera-projection")
          continue;
        auto type = dyn_cast<RecordType>(binding.getInput().getType());
        if (!type || failed(verifyCameraProjection(binding, type.getName(), records, enums)))
          return WalkResult::interrupt();
      }
    if (auto body = dyn_cast<ElementOp>(op); body && body.getItemKind() == ItemKind::RigidBody3D)
      for (auto binding : body.getBody().front().getOps<BindOp>()) {
        if (binding.getName() != "inertia-matrix")
          continue;
        auto type = dyn_cast<RecordType>(binding.getInput().getType());
        for (auto name : {"column-x", "column-y", "column-z"})
          if (!type || recordFieldType(records, enums, type.getName(), name) != "vector3d") {
            binding.emitOpError("RigidBody3D inertia-matrix requires vector3d fields named column-x, column-y and column-z");
            return WalkResult::interrupt();
          }
      }
    if (auto body = dyn_cast<ElementOp>(op);
        body && (body.getItemKind() == ItemKind::RigidBody3D ||
                 body.getItemKind() == ItemKind::CharacterController3D))
      for (auto binding : body.getBody().front().getOps<BindOp>()) {
        if (binding.getName() != "physics-material")
          continue;
        auto type = dyn_cast<RecordType>(binding.getInput().getType());
        if (!type)
          return WalkResult::interrupt();
        for (auto name : {"static-friction", "dynamic-friction", "restitution"})
          if (auto field = recordFieldType(records, enums, type.getName(), name);
              field && *field != "float") {
            binding.emitOpError("physics-material requires a float field named ") << name;
            return WalkResult::interrupt();
          }
      }
    if (auto model = dyn_cast<ElementOp>(op); model && model.getItemKind() == ItemKind::Model3D)
      for (auto binding : model.getBody().front().getOps<BindOp>()) {
        if (binding.getName() == "imported-camera-overrides" ||
            binding.getName() == "imported-light-overrides") {
          auto rows = dyn_cast<RecordListType>(binding.getInput().getType());
          if (failed(verifyImportedNodeOverrides(binding, binding.getName(),
                      rows ? rows.getName() : llvm::StringRef(), records, enums)))
            return WalkResult::interrupt();
          continue;
        }
        if (binding.getName() == "random-instances") {
          auto settings = dyn_cast<RecordType>(binding.getInput().getType());
          if (!settings || failed(verifyRandomInstanceSettings(
                               binding, settings.getName(), records, enums)))
            return WalkResult::interrupt();
          continue;
        }
        if (binding.getName() == "instance-data") {
          auto channels = dyn_cast<RecordType>(binding.getInput().getType());
          if (!channels || failed(verifyInstanceData(binding, channels.getName(),
                                                    "instance-data", records, enums)))
            return WalkResult::interrupt();
          continue;
        }
        if (binding.getName() != "material" && binding.getName() != "material-slots")
          continue;
        if (binding.getName() == "material" && isa<MeshMaterial3DType>(binding.getInput().getType()))
          continue;
        auto type = dyn_cast<RecordType>(binding.getInput().getType());
        if (!type) {
          binding.emitOpError("Model3D material bindings require a record");
          return WalkResult::interrupt();
        }
        if (binding.getName() == "material") {
          if (failed(verifySceneMaterial(binding, type.getName(), records, enums)))
            return WalkResult::interrupt();
        } else {
          auto found = records.find(type.getName());
          if (found == records.end() || enums.contains(type.getName())) {
            binding.emitOpError("unknown Model3D material slots record");
            return WalkResult::interrupt();
          }
          for (const auto &[name, field] : found->second) {
            if (field == "meshmaterial3d")
              continue;
            if (failed(verifySceneMaterial(binding, field, records, enums)))
              return WalkResult::interrupt();
            if (auto slot = recordFieldType(records, enums, field, "slot"); slot && *slot != "string") {
              binding.emitOpError("3D material slot requires a string selector for ") << name;
              return WalkResult::interrupt();
            }
          }
        }
      }
    if (auto path = dyn_cast<ElementOp>(op);
        path && path.getItemKind() == ItemKind::Path3D)
      for (auto binding : path.getBody().front().getOps<BindOp>()) {
        if (binding.getName() == "path-points" &&
            failed(verifySceneRecords(binding, binding.getInput().getType(), records,
                                      enums, "3D path points", {{"position", "point3d"}}, {})))
          return WalkResult::interrupt();
        if (binding.getName() == "material") {
          auto type = dyn_cast<RecordType>(binding.getInput().getType());
          if (!type || failed(verifySceneMaterial(binding, type.getName(), records, enums)))
            return WalkResult::interrupt();
        }
      }
    if (auto decal = dyn_cast<ElementOp>(op);
        decal && decal.getItemKind() == ItemKind::Decal3D)
      for (auto binding : decal.getBody().front().getOps<BindOp>()) {
        if (binding.getName() == "material") {
          auto type = dyn_cast<RecordType>(binding.getInput().getType());
          if (!type || failed(verifySceneMaterial(binding, type.getName(), records, enums)))
            return WalkResult::interrupt();
        }
      }
    if (auto scene = dyn_cast<ElementOp>(op);
        scene && scene.getItemKind() == ItemKind::SceneView3D)
      for (auto binding : scene.getBody().front().getOps<BindOp>())
        if ((binding.getName() == "model" &&
             failed(verifySceneModel(binding, binding.getInput().getType(), records, enums))) ||
            (binding.getName() == "lights" && failed(verifySceneLights(binding, records, enums))) ||
            (binding.getName() == "scissor-rect" && failed(verifySceneScissor(binding, records, enums))) ||
            (binding.getName() == "render-models" && failed(verifyViewportModels(binding, records, enums))) ||
            ((binding.getName() == "environment-sky" || binding.getName() == "skybox-sky") &&
             failed(verifySceneSky(binding, records, enums))) ||
            (binding.getName() == "particle-instance-models" &&
                failed(verifyParticleInstanceModels(binding, records, enums))) ||
            (binding.getName() == "particle-emitters" && failed(verifyParticleEmitters(binding, records, enums))) ||
            (binding.getName() == "particle-affectors" && failed(verifyParticleAffectors(binding, records, enums))) ||
            (binding.getName() == "fog-volumes" && failed(verifyFogVolumes(binding, records, enums))) ||
            (binding.getName() == "section-planes" && failed(verifySectionPlanes(binding, records, enums))) ||
            (binding.getName() == "scene-captures" && failed(verifySceneCaptures(binding, records, enums))) ||
            (binding.getName() == "scene-effects" && failed(verifySceneEffects(binding, records, enums))) ||
            (binding.getName() == "scene-effect-uniforms" &&
             (!isa<RecordType>(binding.getInput().getType()) ||
              failed(verifySceneEffectUniforms(
                  binding, cast<RecordType>(binding.getInput().getType()).getName(), records, enums)))) ||
            (binding.getName() == "reflection-probes" && failed(verifySceneReflections(binding, records, enums))))
          return WalkResult::interrupt();
    for (auto type : op->getResultTypes()) {
      llvm::StringRef name;
      if (auto record = dyn_cast<RecordType>(type))
        name = record.getName();
      else if (auto list = dyn_cast<RecordListType>(type))
        name = list.getName();
      else
        continue;
      if (!records.contains(name)) {
        op->emitOpError("unknown record type ") << name;
        return WalkResult::interrupt();
      }
    }
    if (auto element = dyn_cast<ElementOp>(op);
        element &&
        (failed(verifyViewRecordField(element, records, enums,
                                      "row-height-field", "length")) ||
         failed(verifyViewRecordField(element, records, enums, "section-field",
                                      "string")) ||
         (isVirtualView(element.getItemKind()) &&
          failed(verifyViewRecordField(element, records, enums,
                                       "row-visible-field", "bool"))) ||
         (isRowKeyView(element.getItemKind()) &&
          failed(verifyViewRecordField(element, records, enums, "row-key-field",
                                       "int"))) ||
         (isSelectionList(element.getItemKind()) &&
          failed(verifyViewRecordField(element, records, enums,
                                       "typeahead-field", "string"))) ||
         ((element.getItemKind() == ItemKind::TreeView ||
           element.getItemKind() == ItemKind::StandardTableView) &&
          failed(verifyViewRecordField(element, records, enums, "filter-field",
                                       "string")))))
      return WalkResult::interrupt();
    if (auto element = dyn_cast<ElementOp>(op);
        element && element.getItemKind() == ItemKind::StandardTableView &&
        failed(verifyStandardTable(element, records, enums)))
      return WalkResult::interrupt();
    if (auto element = dyn_cast<ElementOp>(op);
        element &&
        (element.getItemKind() == ItemKind::ComboBox ||
         element.getItemKind() == ItemKind::Tumbler ||
         element.getItemKind() == ItemKind::PathView) &&
        failed(verifyComboModel(element, records, enums, comboValues)))
      return WalkResult::interrupt();
    if (auto element = dyn_cast<ElementOp>(op);
        element && element.getItemKind() == ItemKind::StandardListView) {
      BindOp model;
      BindOp role;
      for (auto bind : element.getBody().front().getOps<BindOp>()) {
        if (bind.getName() == "model")
          model = bind;
        else if (bind.getName() == "text-role")
          role = bind;
      }
      auto record = model ? dyn_cast<RecordListType>(model.getInput().getType()) : RecordListType();
      if (role && !record) {
        role.emitOpError("StandardListView text-role requires a record model");
        return WalkResult::interrupt();
      }
      if (record) {
        std::string field = "text";
        if (role) {
          auto literal = role.getInput().getDefiningOp<LiteralOp>();
          if (!literal) {
            role.emitOpError("StandardListView text-role requires a constant string");
            return WalkResult::interrupt();
          }
          auto parsed = llvm::json::parse(literal.getValue());
          if (!parsed) {
            llvm::consumeError(parsed.takeError());
            return WalkResult::interrupt();
          }
          auto label = parsed->getAsString();
          if (!label)
            return WalkResult::interrupt();
          field = label->str();
        }
        if (recordFieldType(records, enums, record.getName(), field) != "string") {
          model.emitOpError("StandardListView model requires a string field named ") << field;
          return WalkResult::interrupt();
        }
      }
    } else if (auto parser = dyn_cast<ClipboardPasteOp>(op)) {
      auto result = clipboardResult(parser);
      auto link = clipboardTarget(parser);
      if (!result || !link)
        return WalkResult::interrupt();
      auto record = cast<RecordType>(result.getInput().getType());
      auto schema = records.find(record.getName());
      if (schema == records.end() || schema->second.size() != 2 ||
          !llvm::any_of(schema->second, [](const auto &field) {
            return field.first == "accepted" && field.second == "bool";
          }) ||
          !llvm::any_of(schema->second, [&](const auto &field) {
            return field.first == "value" &&
                matchesDeclaredType(link.getInput().getType(), field.second);
          })) {
        parser.emitOpError("requires a result record with accepted: bool and the linked value type");
        return WalkResult::interrupt();
      }
    } else if (auto callback = dyn_cast<CallbackOp>(op)) {
      auto parsed = llvm::json::parse(callback.getParameters());
      if (!parsed) {
        llvm::consumeError(parsed.takeError());
        return WalkResult::interrupt();
      }
      if (auto *parameters = parsed->getAsArray()) {
        for (auto &value : *parameters) {
          auto *parameter = value.getAsObject();
          auto type = parameter ? parameter->getString("ty") : std::nullopt;
          if (!type)
            continue;
          auto name = *type;
          if (recordScalarType(name) || scalarListType(name) ||
              name == "[hit3d]" || name == "[Hit3D]" ||
              name == "[physicscontact3d]" || name == "[PhysicsContact3D]" ||
              name == "[physicshit3d]" || name == "[PhysicsHit3D]" ||
              name == "TouchPoints" || name == "percent")
            continue;
          const bool wellFormed =
              !name.consume_front("[") || name.consume_back("]");
          if (!wellFormed || !records.contains(name)) {
            op->emitOpError("unknown callback parameter type ") << *type;
            return WalkResult::interrupt();
          }
        }
      }
    } else if (auto make = dyn_cast<MakeRecordOp>(op)) {
      const auto &fields =
          records.find(cast<RecordType>(make.getResult().getType()).getName())
              ->second;
      if (fields.size() != make.getFields().size() ||
          !llvm::all_of(llvm::zip(fields, make.getFields()), [](auto pair) {
            return matchesDeclaredType(std::get<1>(pair).getType(),
                                       std::get<0>(pair).second);
          })) {
        op->emitOpError("record operands must match its field types");
        return WalkResult::interrupt();
      }
    } else if (auto update = dyn_cast<UpdateRecordOp>(op)) {
      auto type = cast<RecordType>(update.getResult().getType());
      if (update.getBase().getType() != type ||
          update.getFields().size() != update.getOverrides().size()) {
        op->emitOpError("record update requires a base of its result type and one name per override");
        return WalkResult::interrupt();
      }
      const auto &schema = records.find(type.getName())->second;
      llvm::StringSet<> seen;
      for (auto [field, value] : llvm::zip(update.getFields(), update.getOverrides())) {
        auto name = cast<StringAttr>(field).getValue();
        if (!seen.insert(name).second ||
            !llvm::any_of(schema, [&](const auto &entry) {
              return entry.first == name &&
                     matchesDeclaredType(value.getType(), entry.second);
            })) {
          op->emitOpError("unknown, duplicate or mismatched record update field: ") << name;
          return WalkResult::interrupt();
        }
      }
    } else if (isa<ModelSumPrefixOp, ModelNumericBoundOp, ModelNearestIndexOp,
                   ModelIndexOfOp, ModelFindOp>(op)) {
      auto name = cast<RecordListType>(op->getOperand(0).getType()).getName();
      auto path = op->getAttrOfType<StringAttr>("value").getValue();
      bool bound = isa<ModelNumericBoundOp>(op);
      bool valid = isa<ModelIndexOfOp, ModelFindOp>(op)
          ? recordFieldType(records, enums, name, path) == "string"
          : numericModelField(records, enums, name, path,
                              bound || isa<ModelSumPrefixOp>(op), bound);
      if (!valid) {
        op->emitOpError("invalid model query field: ") << path;
        return WalkResult::interrupt();
      }
    } else if (auto geometry = dyn_cast<GeometryFunctionOp>(op);
               geometry && (geometry.getValue() == "find-navigation-path-3d" ||
                            geometry.getValue() == "plan-navigation-traffic-3d" ||
                            geometry.getValue() == "nearest-reachable-waypoint-3d")) {
      auto points = cast<RecordListType>(op->getOperand(0).getType()).getName();
      auto links = cast<RecordListType>(op->getOperand(1).getType()).getName();
      if (recordFieldType(records, enums, points, "position") != "point3d" ||
          recordFieldType(records, enums, links, "from-node") != "int" ||
          recordFieldType(records, enums, links, "to-node") != "int") {
        op->emitOpError("navigation points require position: point3d and links require integer from-node and to-node");
        return WalkResult::interrupt();
      }
      for (auto [field, expected] : {std::pair<llvm::StringRef, llvm::StringRef>{"enabled", "bool"},
                                    {"two-way", "bool"}, {"penalty", "float"}}) {
        if (auto type = recordFieldType(records, enums, links, field); type && *type != expected) {
          op->emitOpError("invalid navigation link field ") << field << ", expected " << expected;
          return WalkResult::interrupt();
        }
      }
    } else if (auto geometry = dyn_cast<GeometryFunctionOp>(op);
               geometry && (geometry.getValue() == "canvas-read-pixels" ||
                            geometry.getValue() == "canvas-read-viewport-pixels" ||
                            geometry.getValue() == "canvas-data-url" ||
                            geometry.getValue() == "canvas-save")) {
      if (op->getNumOperands() < 2) {
        op->emitOpError("Canvas pixel operations require a snapshot source and a source model");
        return WalkResult::interrupt();
      }
      auto drawing = dyn_cast<RecordType>(op->getOperand(0).getType());
      auto sources = dyn_cast<RecordListType>(op->getOperand(1).getType());
      if (!drawing || !sources) {
        op->emitOpError("Canvas pixel operations require a snapshot source and a source model");
        return WalkResult::interrupt();
      }
      auto commands = recordFieldType(records, enums, drawing.getName(), "commands");
      if (!commands || !commands->starts_with("[") ||
          commands != recordFieldType(records, enums, sources.getName(), "commands")) {
        op->emitOpError("Canvas pixel operation sources require the same command model type");
        return WalkResult::interrupt();
      }
    } else if (auto measure = dyn_cast<SceneMeasurePathOp>(op)) {
      auto name = cast<RecordListType>(measure.getPoints().getType()).getName();
      constexpr std::pair<llvm::StringLiteral, llvm::StringLiteral> fields[] = {
          {"position", "point3d"}, {"follow", "bool"}, {"anchor", "surfaceanchor3d"},
          {"valid", "bool"}, {"segment", "float"}, {"distance", "float"}};
      for (auto [field, expected] : fields) {
        if (recordFieldType(records, enums, name, field) != llvm::StringRef(expected)) {
          op->emitOpError("invalid measurement record field: ") << field;
          return WalkResult::interrupt();
        }
      }
    } else if (isa<ModelFilterOp, ModelLookupOp, ModelSortByOp>(op)) {
      auto name = cast<RecordListType>(op->getResult(0).getType()).getName();
      auto path = op->getAttrOfType<StringAttr>("value").getValue();
      auto type = recordFieldType(records, enums, name, path);
      if (type != "string" && !(isa<ModelSortByOp>(op) && type == "int")) {
        op->emitOpError("invalid record field for model projection: ") << path;
        return WalkResult::interrupt();
      }
    } else if (auto field = dyn_cast<GetFieldOp>(op)) {
      const auto name = cast<RecordType>(field.getInput().getType()).getName();
      auto schema = records.find(name);
      if (schema == records.end() ||
          !llvm::any_of(schema->second, [&](const auto &entry) {
            return entry.first == field.getValue() &&
                   matchesDeclaredType(field.getResult().getType(),
                                       entry.second);
          })) {
        op->emitOpError("unknown record field or mismatched field type: ")
            << field.getValue();
        return WalkResult::interrupt();
      }
    } else if (auto array = dyn_cast<RecordArrayOp>(op)) {
      auto name = cast<RecordListType>(array.getResult().getType()).getName();
      if (!llvm::all_of(array.getItems(), [&](Value item) {
            return cast<RecordType>(item.getType()).getName() == name;
          })) {
        op->emitOpError("array items must match the record list type");
        return WalkResult::interrupt();
      }
    }
    return WalkResult::advance();
  });
  return failure(verified.wasInterrupted());
}

LogicalResult verifyModule(ModuleOp module) {
  Components components;
  Records records;
  EnumLayouts enums;
  bool hasTranslationCatalog = false;
  for (Operation &op : module.getBody()->getOperations()) {
    if (isa<FontOp>(op))
      continue;
    if (isa<TranslationCatalogOp>(op)) {
      if (hasTranslationCatalog)
        return op.emitOpError("only one translation catalog can be declared");
      hasTranslationCatalog = true;
      continue;
    }
    if (auto record = dyn_cast<RecordDeclOp>(op)) {
      if (failed(indexRecord(record, records, enums)))
        return failure();
      continue;
    }
    auto component = dyn_cast<ComponentOp>(op);
    if (!component)
      return op.emitOpError(
          "expected xr.component, xr.record_decl, xr.font or xr.translation_catalog at module scope");
    if (!components.try_emplace(component.getSymName(), component).second)
      return op.emitOpError("duplicate component ") << component.getSymName();
  }
  ComboValueTypes comboValues;
  if (failed(verifyRecordLayouts(module, records, enums)) ||
      failed(verifyRecords(module, records, enums, comboValues)))
    return failure();
  for (auto &entry : components)
    if (failed(verifyReferences(entry.getValue(), components, comboValues)))
      return failure();
  llvm::DenseSet<Operation *> active, done;
  for (auto &entry : components)
    if (failed(verifyInstanceTree(entry.getValue(), components, active, done)))
      return failure();
  // Preserve the most specific error for invalid parents and model fields
  // before checking the intrinsic binding contract.
  return failure(module.walk([](ElementOp element) {
    return failed(verifyIntrinsicBindings(element)) ? WalkResult::interrupt()
                                                     : WalkResult::advance();
  }).wasInterrupted());
}
} // namespace xrack::dialect
