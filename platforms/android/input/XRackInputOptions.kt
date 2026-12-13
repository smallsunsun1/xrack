package dev.xrack.platform

import android.text.InputType
import android.view.inputmethod.EditorInfo

// The advertised primary key is a submit even when keyboard-navigation is off.
// Independent IME arrows must not activate a different primary action (e.g. Send).
internal fun xrackEditorAction(requested: Int, options: Int): Int? {
    val primary = options and EditorInfo.IME_MASK_ACTION
    return when (requested) {
        primary, EditorInfo.IME_ACTION_UNSPECIFIED, EditorInfo.IME_ACTION_DONE -> 0
        EditorInfo.IME_ACTION_PREVIOUS -> if (options and EditorInfo.IME_FLAG_NAVIGATE_PREVIOUS != 0) 1 else null
        EditorInfo.IME_ACTION_NEXT -> if (options and EditorInfo.IME_FLAG_NAVIGATE_NEXT != 0) 2 else null
        else -> null
    }
}

internal fun xrackInputType(keyboard: Int, multiline: Boolean = false): Int = when (keyboard) {
    1 -> InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD
    2 -> InputType.TYPE_CLASS_NUMBER or InputType.TYPE_NUMBER_FLAG_SIGNED
    3 -> InputType.TYPE_CLASS_NUMBER or InputType.TYPE_NUMBER_FLAG_SIGNED or InputType.TYPE_NUMBER_FLAG_DECIMAL
    5 -> InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS
    6 -> InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI
    7 -> InputType.TYPE_CLASS_PHONE
    else -> InputType.TYPE_CLASS_TEXT or if (multiline) InputType.TYPE_TEXT_FLAG_MULTI_LINE else 0
}

internal fun xrackAssistedInputType(inputType: Int, assistance: Int): Int {
    if (inputType and InputType.TYPE_MASK_CLASS != InputType.TYPE_CLASS_TEXT) return inputType
    val capitalization = when (assistance and 3) {
        1 -> InputType.TYPE_TEXT_FLAG_CAP_WORDS
        2 -> InputType.TYPE_TEXT_FLAG_CAP_SENTENCES
        3 -> InputType.TYPE_TEXT_FLAG_CAP_CHARACTERS
        else -> 0
    }
    val correction = if ((assistance shr 2) and 3 == 1) 0 else InputType.TYPE_TEXT_FLAG_AUTO_CORRECT
    return inputType or capitalization or correction
}
