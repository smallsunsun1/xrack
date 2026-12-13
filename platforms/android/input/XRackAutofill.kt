package dev.xrack.platform

import android.graphics.Rect
import android.util.SparseArray
import android.view.View
import android.view.ViewStructure
import android.view.autofill.AutofillManager
import android.view.autofill.AutofillValue
import kotlin.math.ceil
import kotlin.math.floor

internal class XRackAutofillField(
    val id: Int,
    val kind: Int,
    private val keyboard: Int,
    val focused: Boolean,
    private val x: Float,
    private val y: Float,
    private val width: Float,
    private val height: Float,
    val text: String,
) {
    val hint: String get() = when (kind) {
        1 -> View.AUTOFILL_HINT_USERNAME
        2 -> View.AUTOFILL_HINT_PASSWORD
        3 -> "newPassword"
        4 -> "smsOTPCode"
        5 -> View.AUTOFILL_HINT_EMAIL_ADDRESS
        6 -> View.AUTOFILL_HINT_PHONE
        7 -> "personName"
        8 -> "personGivenName"
        9 -> "personMiddleName"
        10 -> "personFamilyName"
        11 -> View.AUTOFILL_HINT_POSTAL_ADDRESS
        12 -> "streetAddress"
        13 -> "extendedAddress"
        14 -> "addressLocality"
        15 -> "addressRegion"
        16 -> View.AUTOFILL_HINT_POSTAL_CODE
        17 -> "addressCountry"
        18 -> "dependentLocality"
        else -> error("Unknown XRack autofill hint")
    }

    val inputType: Int get() = xrackInputType(keyboard)

    fun bounds(density: Float): Rect = Rect(
        floor(x * density).toInt(), floor(y * density).toInt(),
        ceil((x + width) * density).toInt(), ceil((y + height) * density).toInt(),
    )
}

internal class XRackAutofill(
    private val view: View,
    private val rootCoordinates: Boolean,
    private val fields: () -> Array<XRackAutofillField>,
    private val fill: (List<Pair<Int, String>>) -> Unit,
) {
    private val manager = view.context.getSystemService(AutofillManager::class.java)
    private var entered: Int? = null
    private var values = emptyMap<Int, String>()

    fun provide(structure: ViewStructure) {
        val parent = view.autofillId ?: return
        val children = fields()
        if (children.isEmpty()) return
        val offset = structure.addChildCount(children.size)
        val density = view.resources.displayMetrics.density
        val originOffset = IntArray(2)
        if (rootCoordinates) {
            val origin = IntArray(2)
            view.rootView.getLocationOnScreen(origin)
            view.getLocationOnScreen(originOffset)
            originOffset[0] = origin[0] - originOffset[0]
            originOffset[1] = origin[1] - originOffset[1]
        }
        children.forEachIndexed { index, field ->
            val child = structure.newChild(offset + index)
            val bounds = field.bounds(density)
            bounds.offset(originOffset[0], originOffset[1])
            child.setId(field.id, null, null, null)
            child.setAutofillId(parent, field.id)
            child.setClassName("android.widget.EditText")
            child.setDimens(bounds.left, bounds.top, 0, 0, bounds.width(), bounds.height())
            child.setEnabled(true)
            child.setFocusable(true)
            child.setFocused(field.focused)
            child.setVisibility(View.VISIBLE)
            child.setInputType(field.inputType)
            child.setAutofillType(View.AUTOFILL_TYPE_TEXT)
            child.setAutofillHints(arrayOf(field.hint))
            child.setDataIsSensitive(true)
            child.setAutofillValue(AutofillValue.forText(field.text))
        }
    }

    fun apply(dataset: SparseArray<AutofillValue>) {
        val changes = ArrayList<Pair<Int, String>>(dataset.size())
        for (index in 0 until dataset.size()) {
            val value = dataset.valueAt(index)
            if (value.isText) changes.add(dataset.keyAt(index) to value.textValue.toString())
        }
        if (changes.isNotEmpty()) fill(changes)
    }

    fun sync(eligibleEditor: Boolean) {
        if (!eligibleEditor && entered == null) return
        val manager = manager?.takeIf { it.isEnabled } ?: return
        val current = fields()
        val focused = current.firstOrNull(XRackAutofillField::focused)
        if (entered != focused?.id) {
            entered?.let { manager.notifyViewExited(view, it) }
            entered = focused?.id
            if (focused != null) {
                val origin = IntArray(2)
                (if (rootCoordinates) view.rootView else view).getLocationOnScreen(origin)
                val bounds = focused.bounds(view.resources.displayMetrics.density)
                bounds.offset(origin[0], origin[1])
                manager.notifyViewEntered(view, focused.id, bounds)
            }
        }
        val previous = values
        values = current.associate { it.id to it.text }
        current.forEach { field ->
            if (previous.containsKey(field.id) && previous[field.id] != field.text) {
                manager.notifyValueChanged(view, field.id, AutofillValue.forText(field.text))
            }
        }
    }

    fun reset() {
        entered?.let { manager?.notifyViewExited(view, it) }
        entered = null
        values = emptyMap()
    }
}
