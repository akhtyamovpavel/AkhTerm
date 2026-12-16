package org.akhterm.mobile.data.network

import kotlinx.coroutines.test.runTest
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okio.Buffer
import org.akhterm.mobile.data.model.PairedCredentials
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class RemoteApiClientUploadTest {

    @Test
    fun uploadsBinaryPayloadWithCyrillicFilenameAndPrompt() = runTest {
        val server = MockWebServer()
        server.enqueue(
            MockResponse()
                .setResponseCode(200)
                .setBody("""{"ok":true,"pane_id":"42","path":"/tmp/akhterm-uploads/shot.png","filename":"Скриншот_ошибки.png","bytes":4,"inserted":true,"prompt_sent":true,"remote_host":null}"""),
        )
        server.start()
        try {
            val client = RemoteApiClient()
            val creds = PairedCredentials(
                baseUrl = server.url("/").toString().trimEnd('/'),
                deviceId = "dev-1",
                token = "0123456789abcdef0123456789abcdef",
                hostName = "laptop",
            )
            val payload = byteArrayOf(0xFF.toByte(), 0xD8.toByte(), 0xFF.toByte(), 0xE0.toByte())
            val res = client.uploadPaneFile(
                creds = creds,
                paneId = "42",
                fileName = "Скриншот ошибки.png",
                mimeType = "image/jpeg",
                bytes = payload,
                insert = true,
                enter = true,
                prompt = "Почини C++ 2+2=4",
            )
            assertTrue("Expected upload success: $res", res.isSuccess)
            val body = res.getOrThrow()
            assertEquals(4L, body.bytes)
            assertTrue(body.promptSent)

            val recorded = server.takeRequest()
            assertEquals("POST", recorded.method)
            assertTrue(recorded.path!!.startsWith("/api/v2/panes/42/upload?"))
            assertTrue(recorded.path!!.contains("insert=1"))
            assertTrue(recorded.path!!.contains("enter=1"))
            assertTrue(recorded.path!!.contains("prompt="))
            assertEquals("Bearer 0123456789abcdef0123456789abcdef", recorded.getHeader("Authorization"))
            assertTrue(recorded.getHeader("X-Filename")!!.all { it.code in 0x20..0x7E })
            assertArrayEquals(payload, recorded.body.readByteArray())
        } finally {
            server.shutdown()
        }
    }

    @Test
    fun listsDownloadsAndHandlesArtifactErrors() = runTest {
        val server = MockWebServer()
        val pngBytes = byteArrayOf(0x89.toByte(), 0x50, 0x4E, 0x47, 0x0D, 0x0A)
        server.enqueue(
            MockResponse()
                .setResponseCode(200)
                .setBody("""{"ok":true,"pane_id":"42","artifacts":[{"id":"0123456789abcdef01234567","name":"plot.png","rel_path":"plot.png","mime":"image/png","bytes":6,"mtime_unix":1765840000,"is_image":true,"source":"tail"}]}"""),
        )
        server.enqueue(
            MockResponse()
                .setResponseCode(200)
                .addHeader("Content-Type", "image/png")
                .setBody(Buffer().write(pngBytes)),
        )
        server.enqueue(
            MockResponse()
                .setResponseCode(404)
                .setBody("""{"error":"artifact not found"}"""),
        )
        server.start()
        try {
            val client = RemoteApiClient()
            val creds = PairedCredentials(
                baseUrl = server.url("/").toString().trimEnd('/'),
                deviceId = "dev-1",
                token = "0123456789abcdef0123456789abcdef",
                hostName = "laptop",
            )
            val listRes = client.getPaneArtifacts(creds, "42")
            assertTrue("Expected list success: $listRes", listRes.isSuccess)
            val items = listRes.getOrThrow().artifacts
            assertEquals(1, items.size)
            assertEquals("plot.png", items[0].name)
            assertTrue(items[0].isImage)

            val blobRes = client.downloadPaneArtifact(creds, "42", items[0].id)
            assertTrue("Expected download success: $blobRes", blobRes.isSuccess)
            assertArrayEquals(pngBytes, blobRes.getOrThrow())

            val missingRes = client.downloadPaneArtifact(creds, "42", "ffffffffffffffffffffffff")
            assertTrue("Expected 404 failure", missingRes.isFailure)
            val err = missingRes.exceptionOrNull() as ApiException
            assertEquals(404, err.httpCode)
            assertEquals("artifact not found", err.message)

            val r1 = server.takeRequest()
            val r2 = server.takeRequest()
            assertEquals("/api/v2/panes/42/artifacts", r1.path)
            assertEquals("/api/v2/panes/42/artifacts/0123456789abcdef01234567", r2.path)
        } finally {
            server.shutdown()
        }
    }
}
