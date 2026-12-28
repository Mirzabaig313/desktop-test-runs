package dev.framebind.plugin.filepicker

import android.content.ContentResolver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.CancellationSignal
import android.os.OperationCanceledException
import android.os.ParcelFileDescriptor
import android.os.Process
import android.provider.OpenableColumns
import java.io.FileInputStream
import java.io.FileNotFoundException
import java.io.IOException
import java.io.InputStream
import java.util.concurrent.atomic.AtomicReference

/**
 * The platform calls behind the picker and the read. The checks on what they return are the
 * plugin's.
 */
internal interface DocumentSource {
    val appUid: Int

    /** Any thread. */
    fun intentFor(request: OpenDocumentRequest): Intent

    /** Main thread. */
    fun documentOf(data: Intent?): PickedDocument?

    /** Read thread. Null when no provider resolves. */
    fun providerUid(authority: String): Int?
}

internal interface PickedDocument {
    val scheme: String?

    val authority: String?

    fun newRead(): DocumentRead
}

/**
 * [cancel] may run on any thread, before [open] or after [close]. The rest runs on the read thread.
 */
internal interface DocumentRead {
    /**
     * Returns the size the provider reports, or -1 if unknown (a pipe). Blocks. @throws IOException
     * or a `RuntimeException` when the document cannot be opened.
     */
    fun open(): Long

    fun displayName(): String?

    fun mimeType(): String?

    /** The caller does not close it; [close] does. */
    fun stream(): InputStream

    /**
     * Cancels an open in progress and closes the descriptor, to end a blocked read. Not checked on
     * a device.
     */
    fun cancel()

    fun close()
}

/** Takes the application context, whose resolver and package manager work on any thread. */
internal class AndroidDocumentSource(context: Context) : DocumentSource {
    private val resolver: ContentResolver = context.contentResolver
    private val packages: PackageManager = context.packageManager

    override val appUid: Int = Process.myUid()

    override fun intentFor(request: OpenDocumentRequest): Intent {
        val intent = Intent(request.action).addCategory(request.category).setType(request.type)
        request.mimeTypes?.let { intent.putExtra(Intent.EXTRA_MIME_TYPES, it.toTypedArray()) }
        return intent
    }

    override fun documentOf(data: Intent?): PickedDocument? =
        data?.data?.let { AndroidPickedDocument(resolver, it) }

    override fun providerUid(authority: String): Int? {
        val info = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            packages.resolveContentProvider(authority, PackageManager.ComponentInfoFlags.of(0))
        } else {
            // The other overload needs API 33.
            @Suppress("DEPRECATION")
            packages.resolveContentProvider(authority, 0)
        }
        return info?.applicationInfo?.uid
    }
}

private class AndroidPickedDocument(
    private val resolver: ContentResolver,
    private val uri: Uri,
) : PickedDocument {
    override val scheme: String? = uri.scheme
    override val authority: String? = uri.authority

    override fun newRead(): DocumentRead = AndroidDocumentRead(resolver, uri)
}

/**
 * [cancel] cancels the signal and closes the descriptor the stream shares. That the close wakes a
 * blocked read is not checked on a device.
 */
private class AndroidDocumentRead(
    private val resolver: ContentResolver,
    private val uri: Uri,
) : DocumentRead {
    private val signal = CancellationSignal()
    private val descriptor = AtomicReference<ParcelFileDescriptor?>(null)

    override fun open(): Long {
        val opened = resolver.openFileDescriptor(uri, "r", signal)
            ?: throw FileNotFoundException("no descriptor")
        descriptor.set(opened)
        // Cancelled while the provider opened it: there was no descriptor to close then.
        if (signal.isCanceled) {
            close()
            throw OperationCanceledException()
        }
        return opened.statSize
    }

    override fun displayName(): String? = try {
        resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null, signal)
            ?.use { cursor ->
                val column = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                if (column >= 0 && cursor.moveToFirst() && !cursor.isNull(column)) {
                    cursor.getString(column)
                } else {
                    null
                }
            }
    } catch (e: RuntimeException) {
        // The name is optional.
        null
    }

    override fun mimeType(): String? = try {
        resolver.getType(uri)
    } catch (e: RuntimeException) {
        null
    }

    override fun stream(): InputStream {
        val opened = descriptor.get() ?: throw IOException("closed")
        return FileInputStream(opened.fileDescriptor)
    }

    override fun cancel() {
        signal.cancel()
        close()
    }

    override fun close() {
        try {
            descriptor.getAndSet(null)?.close()
        } catch (e: IOException) {
            // Already closed, or the provider is gone.
        }
    }
}
