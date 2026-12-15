package org.akhterm.mobile.ui.upload

import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import androidx.core.content.FileProvider
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.akhterm.mobile.data.network.RemoteApiClient
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

data class PreparedUpload(
    val fileName: String,
    val mimeType: String?,
    val bytes: ByteArray,
)

data class CameraCaptureTarget(
    val file: File,
    val uri: Uri,
    val fileName: String,
)

object AttachmentHelper {
    fun createCameraCaptureTarget(context: Context): CameraCaptureTarget {
        val dir = File(context.cacheDir, "captures").apply { mkdirs() }
        val stamp = SimpleDateFormat("yyyyMMdd-HHmmss", Locale.US).format(Date())
        val name = "photo-$stamp.jpg"
        val file = File(dir, name)
        val uri = FileProvider.getUriForFile(
            context,
            "${context.packageName}.fileprovider",
            file,
        )
        return CameraCaptureTarget(file = file, uri = uri, fileName = name)
    }

    suspend fun readUriForUpload(
        context: Context,
        uri: Uri,
        fallbackName: String = "upload.bin",
        maxBytes: Int = RemoteApiClient.MAX_UPLOAD_BYTES,
    ): Result<PreparedUpload> = withContext(Dispatchers.IO) {
        runCatching {
            val resolver = context.contentResolver
            val mimeType = resolver.getType(uri)
            val displayName = queryDisplayName(context, uri)?.takeIf { it.isNotBlank() } ?: fallbackName
            val input = resolver.openInputStream(uri)
                ?: throw IOException("Unable to read selected file")
            val bytes = input.use { stream ->
                val out = ByteArrayOutputStream()
                val buf = ByteArray(16 * 1024)
                var total = 0
                while (true) {
                    val read = stream.read(buf)
                    if (read <= 0) break
                    total += read
                    if (total > maxBytes) {
                        throw IOException("File exceeds 25 MB limit")
                    }
                    out.write(buf, 0, read)
                }
                out.toByteArray()
            }
            if (bytes.isEmpty()) {
                throw IOException("Selected file is empty")
            }
            PreparedUpload(fileName = displayName, mimeType = mimeType, bytes = bytes)
        }
    }

    private fun queryDisplayName(context: Context, uri: Uri): String? {
        if (uri.scheme == "file") {
            return uri.lastPathSegment
        }
        return runCatching {
            context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { cursor ->
                if (cursor.moveToFirst()) {
                    val idx = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                    if (idx >= 0) cursor.getString(idx) else null
                } else {
                    null
                }
            }
        }.getOrNull()
    }

    fun formatByteSize(bytes: Long): String = when {
        bytes < 1024L -> "$bytes B"
        bytes < 1024L * 1024L -> "${(bytes + 512L) / 1024L} KB"
        else -> String.format(Locale.US, "%.1f MB", bytes.toDouble() / (1024.0 * 1024.0))
    }
}
