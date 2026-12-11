package dev.xrack.platform

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.provider.ContactsContract
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** Pick one phone number or email address through the system contacts interface. */
object XRackContactPicker {
    enum class Field(internal val mimeType: String, internal val column: String) {
        Phone(ContactsContract.CommonDataKinds.Phone.CONTENT_TYPE, ContactsContract.CommonDataKinds.Phone.NUMBER),
        Email(ContactsContract.CommonDataKinds.Email.CONTENT_TYPE, ContactsContract.CommonDataKinds.Email.ADDRESS),
    }

    data class Selection(val name: String, val value: String)

    /** Returns null on cancellation. The selected row is read while its temporary grant is held. */
    suspend fun pick(activity: Activity, field: Field): Selection? =
        XRackPicker.open(activity, { host, requestCode -> launch(host, requestCode, field) }) { host, result ->
            withContext(Dispatchers.IO) { readSelection(host, result, field) }
        }

    @Suppress("DEPRECATION")
    private fun launch(activity: Activity, requestCode: Int, field: Field) {
        activity.startActivityForResult(Intent(Intent.ACTION_PICK).setType(field.mimeType), requestCode)
    }

    private fun readSelection(context: Context, result: Intent?, field: Field): Selection {
        val row = requireNotNull(result?.data) { "The contact picker returned no result." }
        require(row.scheme == "content") { "The contact picker returned an invalid URI." }
        val columns = arrayOf(ContactsContract.Contacts.DISPLAY_NAME, field.column)
        val selection = context.contentResolver.query(row, columns, null, null, null)?.use { cursor ->
            if (cursor.moveToFirst()) Selection(cursor.getString(0).orEmpty(), cursor.getString(1).orEmpty()) else null
        }
        return requireNotNull(selection?.takeIf { it.value.isNotBlank() }) {
            "The selected contact did not provide the requested property."
        }
    }
}
