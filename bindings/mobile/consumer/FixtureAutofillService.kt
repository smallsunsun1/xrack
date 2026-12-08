package dev.xrack.sdk.consumer

import android.app.assist.AssistStructure
import android.os.CancellationSignal
import android.service.autofill.AutofillService
import android.service.autofill.Dataset
import android.service.autofill.FillCallback
import android.service.autofill.FillRequest
import android.service.autofill.FillResponse
import android.service.autofill.SaveCallback
import android.service.autofill.SaveRequest
import android.view.autofill.AutofillId
import android.view.autofill.AutofillValue
import android.widget.RemoteViews

/** Autofill provider for the SDK consumer's synthetic form. */
@Suppress("DEPRECATION")
class FixtureAutofillService : AutofillService() {
    override fun onFillRequest(request: FillRequest, cancellation: CancellationSignal, callback: FillCallback) {
        val structure = request.fillContexts.lastOrNull()?.structure
        if (structure == null || structure.activityComponent.packageName !in
            setOf(packageName, "dev.xrack.mobile_autofill", "dev.xrack.mobile_contact_autofill")) {
            callback.onSuccess(null)
            return
        }
        val fields = mutableMapOf<String, AutofillId>()
        fun visit(node: AssistStructure.ViewNode) {
            node.autofillHints?.singleOrNull()?.let { hint ->
                node.autofillId?.let { id -> fields[hint] = id }
            }
            for (child in 0 until node.childCount) visit(node.getChildAt(child))
        }
        for (window in 0 until structure.windowNodeCount) visit(structure.getWindowNodeAt(window).rootViewNode)

        val login = mapOf("username" to "tester@example.invalid", "password" to "Fixture-35!", "smsOTPCode" to "123456")
        val shipping = mapOf(
            "personName" to "River Stone", "personGivenName" to "River", "personMiddleName" to "Avery",
            "personFamilyName" to "Stone", "emailAddress" to "river@example.invalid", "phone" to "+1 202 555 0147",
            "postalAddress" to "25 North Lane, Unit 3", "streetAddress" to "25 North Lane", "extendedAddress" to "Unit 3",
            "addressLocality" to "Montréal", "addressRegion" to "Québec", "dependentLocality" to "Ville-Marie",
            "postalCode" to "H2X 1Y4", "addressCountry" to "Canada",
        )
        val (caption, expected) = when (fields.keys) {
            login.keys -> "Fill XRack test form" to login
            shipping.keys -> "Fill XRack shipping details" to shipping
            else -> {
                callback.onSuccess(null)
                return
            }
        }
        val presentation = RemoteViews(packageName, android.R.layout.simple_list_item_1).apply {
            setTextViewText(android.R.id.text1, caption)
        }
        val dataset = Dataset.Builder(presentation)
        for ((hint, text) in expected) dataset.setValue(fields.getValue(hint), AutofillValue.forText(text))
        callback.onSuccess(FillResponse.Builder().addDataset(dataset.build()).build())
    }

    override fun onSaveRequest(request: SaveRequest, callback: SaveCallback) = callback.onSuccess()
}
