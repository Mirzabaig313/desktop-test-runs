package dev.framebind.plugin.securestore

import android.content.ContentProvider
import android.content.ContentValues
import android.content.Context
import android.database.Cursor
import android.net.Uri
import android.os.Bundle

/**
 * The app's second process, with a store of its own: [put] and [get] below run there, and return
 * when it answered. It offers no data.
 */
class SecondProcess : ContentProvider() {
    private val store by lazy { LabStore(checkNotNull(context)) }

    override fun onCreate() = true

    override fun call(method: String, name: String?, extras: Bundle?): Bundle {
        val answer = when (method) {
            PUT -> store.put(checkNotNull(name), LabStore.valueOf(seedOf(extras), SIZE_BYTES))
            else -> store.get(checkNotNull(name))
        }
        return Bundle().apply { putString(ANSWER, answer) }
    }

    private fun seedOf(extras: Bundle?) = checkNotNull(extras).getInt(SEED)

    override fun query(
        uri: Uri,
        projection: Array<String>?,
        selection: String?,
        selectionArgs: Array<String>?,
        sortOrder: String?,
    ): Cursor? = null

    override fun getType(uri: Uri): String? = null
    override fun insert(uri: Uri, values: ContentValues?): Uri? = null
    override fun delete(uri: Uri, selection: String?, selectionArgs: Array<String>?) = 0
    override fun update(
        uri: Uri,
        values: ContentValues?,
        selection: String?,
        selectionArgs: Array<String>?,
    ) = 0

    companion object {
        const val SIZE_BYTES = 1_000
        private const val PUT = "put"
        private const val GET = "get"
        private const val SEED = "seed"
        private const val ANSWER = "answer"

        /** Any other process of the app. */
        fun put(context: Context, name: String, seed: Int): String =
            ask(context, PUT, name, Bundle().apply { putInt(SEED, seed) })

        fun get(context: Context, name: String): String = ask(context, GET, name, null)

        private fun ask(context: Context, method: String, name: String, extras: Bundle?): String {
            val uri = Uri.parse("content://${context.packageName}.second")
            val answer = context.contentResolver.call(uri, method, name, extras)
            return answer?.getString(ANSWER) ?: "NO ANSWER"
        }
    }
}
