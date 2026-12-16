package org.akhterm.mobile.ui.upload

import android.app.Activity
import android.content.ClipData
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Matrix
import android.media.ExifInterface
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.MediaStore
import android.provider.OpenableColumns
import androidx.core.content.FileProvider
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.akhterm.mobile.data.model.PaneArtifactInfo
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
) {
    override fun equals(other: Any?): Boolean {
        if (this === other) return true
        if (other !is PreparedUpload) return false
        return fileName == other.fileName && mimeType == other.mimeType && bytes.contentEquals(other.bytes)
    }

    override fun hashCode(): Int {
        var r = fileName.hashCode()
        r = 31 * r + (mimeType?.hashCode() ?: 0)
        r = 31 * r + bytes.contentHashCode()
        return r
    }
}

data class CameraCaptureTarget(
    val file: File,
    val uri: Uri,
    val fileName: String,
)

object AttachmentHelper {
    private const val MAX_CACHED_FILES = 20
    private const val CACHE_TTL_MS = 24L * 3600L * 1000L

    fun createCameraCaptureTarget(context: Context): CameraCaptureTarget {
        val dir = File(context.cacheDir, "captures").apply { mkdirs() }
        pruneCacheDir(dir)
        val stamp = SimpleDateFormat("yyyyMMdd-HHmmss", Locale.US).format(Date())
        val name = "photo-$stamp.jpg"
        val file = File(dir, name)
        val uri = FileProvider.getUriForFile(context, "${context.packageName}.fileprovider", file)
        return CameraCaptureTarget(file = file, uri = uri, fileName = name)
    }

    fun uriForCachedFile(context: Context, file: File): Uri =
        FileProvider.getUriForFile(context, "${context.packageName}.fileprovider", file)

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
                    if (total > maxBytes) throw IOException("File exceeds 25 MB limit")
                    out.write(buf, 0, read)
                }
                out.toByteArray()
            }
            if (bytes.isEmpty()) throw IOException("Selected file is empty")
            PreparedUpload(fileName = displayName, mimeType = mimeType, bytes = bytes)
        }
    }

    fun decodeSampledBitmap(bytes: ByteArray, maxDimension: Int = 1024): Bitmap? {
        return runCatching {
            val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
            val width = bounds.outWidth
            val height = bounds.outHeight
            if (width <= 0 || height <= 0) return null
            var sample = 1
            while (width / sample > maxDimension || height / sample > maxDimension) {
                sample *= 2
            }
            val opts = BitmapFactory.Options().apply { inSampleSize = sample }
            val raw = BitmapFactory.decodeByteArray(bytes, 0, bytes.size, opts) ?: return null
            applyExifOrientation(raw, bytes)
        }.getOrNull()
    }

    private fun applyExifOrientation(bitmap: Bitmap, bytes: ByteArray): Bitmap {
        val orientation = runCatching {
            ExifInterface(bytes.inputStream()).getAttributeInt(
                ExifInterface.TAG_ORIENTATION,
                ExifInterface.ORIENTATION_NORMAL,
            )
        }.getOrDefault(ExifInterface.ORIENTATION_NORMAL)
        val matrix = Matrix()
        when (orientation) {
            ExifInterface.ORIENTATION_ROTATE_90 -> matrix.postRotate(90f)
            ExifInterface.ORIENTATION_ROTATE_180 -> matrix.postRotate(180f)
            ExifInterface.ORIENTATION_ROTATE_270 -> matrix.postRotate(270f)
            ExifInterface.ORIENTATION_FLIP_HORIZONTAL -> matrix.postScale(-1f, 1f)
            ExifInterface.ORIENTATION_FLIP_VERTICAL -> matrix.postScale(1f, -1f)
            ExifInterface.ORIENTATION_TRANSPOSE -> { matrix.postRotate(90f); matrix.postScale(-1f, 1f) }
            ExifInterface.ORIENTATION_TRANSVERSE -> { matrix.postRotate(270f); matrix.postScale(-1f, 1f) }
            else -> return bitmap
        }
        val rotated = Bitmap.createBitmap(bitmap, 0, 0, bitmap.width, bitmap.height, matrix, true)
        if (rotated !== bitmap) bitmap.recycle()
        return rotated
    }

    private fun safeUnicodeFileName(raw: String): String {
        val cleaned = raw.replace(Regex("[\\\\/:*?\"<>|\\p{Cntrl}]"), "_").trim().trimStart('.')
        return cleaned.ifBlank { "artifact.bin" }.take(120)
    }

    private fun pruneCacheDir(dir: File) {
        val files = dir.listFiles()?.filter { it.isFile } ?: return
        val cutoff = System.currentTimeMillis() - CACHE_TTL_MS
        val remaining = mutableListOf<File>()
        for (f in files) {
            if (f.lastModified() < cutoff) f.delete() else remaining.add(f)
        }
        if (remaining.size > MAX_CACHED_FILES) {
            remaining.sortedBy { it.lastModified() }
                .take(remaining.size - MAX_CACHED_FILES)
                .forEach { it.delete() }
        }
    }

    suspend fun shareArtifact(
        context: Context,
        artifact: PaneArtifactInfo,
        bytes: ByteArray,
    ): Result<Unit> = withContext(Dispatchers.IO) {
        runCatching {
            val dir = File(context.cacheDir, "artifacts").apply { mkdirs() }
            pruneCacheDir(dir)
            val safeName = safeUnicodeFileName(artifact.name)
            val cached = File(dir, "${artifact.id.take(8)}-$safeName")
            cached.writeBytes(bytes)
            val uri = FileProvider.getUriForFile(context, "${context.packageName}.fileprovider", cached)
            val mime = artifact.mime.substringBefore(';').trim().ifBlank { "*/*" }
            val shareIntent = Intent(Intent.ACTION_SEND).apply {
                type = mime
                putExtra(Intent.EXTRA_STREAM, uri)
                putExtra(Intent.EXTRA_SUBJECT, artifact.name)
                clipData = ClipData.newRawUri(artifact.name, uri)
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            val chooser = Intent.createChooser(shareIntent, artifact.name).apply {
                if (context !is Activity) addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            }
            withContext(Dispatchers.Main) {
                context.startActivity(chooser)
            }
        }
    }

    suspend fun saveArtifactToDownloads(
        context: Context,
        artifact: PaneArtifactInfo,
        bytes: ByteArray,
    ): Result<String> = withContext(Dispatchers.IO) {
        runCatching {
            val safeName = safeUnicodeFileName(artifact.name)
            val mime = artifact.mime.substringBefore(';').trim().ifBlank { "application/octet-stream" }
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                val values = ContentValues().apply {
                    put(MediaStore.Downloads.DISPLAY_NAME, safeName)
                    put(MediaStore.Downloads.MIME_TYPE, mime)
                    put(MediaStore.Downloads.RELATIVE_PATH, Environment.DIRECTORY_DOWNLOADS + "/AkhTerm")
                    put(MediaStore.Downloads.IS_PENDING, 1)
                }
                val resolver = context.contentResolver
                val uri = resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)
                    ?: throw IOException("Failed to create Downloads entry")
                try {
                    resolver.openOutputStream(uri)?.use { it.write(bytes) }
                        ?: throw IOException("Failed to open Downloads output stream")
                    values.clear()
                    values.put(MediaStore.Downloads.IS_PENDING, 0)
                    resolver.update(uri, values, null, null)
                } catch (e: Exception) {
                    resolver.delete(uri, null, null)
                    throw e
                }
                "Downloads/AkhTerm/$safeName"
            } else {
                val baseDir = context.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS)
                    ?: throw IOException("External downloads storage unavailable")
                val dir = File(baseDir, "AkhTerm").apply { mkdirs() }
                val outFile = File(dir, safeName)
                outFile.writeBytes(bytes)
                "AkhTerm/$safeName"
            }
        }
    }

    private fun queryDisplayName(context: Context, uri: Uri): String? {
        if (uri.scheme == "file") return uri.lastPathSegment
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
