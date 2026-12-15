package org.akhterm.mobile.data.network

import kotlinx.coroutines.test.runTest
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.akhterm.mobile.data.model.PairedCredentials
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class RemoteApiClientUploadTest {

    @Test
    fun uploadsBinaryPayloadWithFilenameAndAuthHeader() = runTest {
        val server = MockWebServer()
        server.enqueue(
            MockResponse()
                .setResponseCode(200)
                .setBody("""{"ok":true,"pane_id":"42","path":"/tmp/akhterm-uploads/photo.jpg","filename":"photo.jpg","bytes":4,"inserted":true,"remote_host":null}"""),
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
                fileName = "photo.jpg",
                mimeType = "image/jpeg",
                bytes = payload,
                insert = true,
                enter = false,
            )
            assertTrue("Expected upload success: $res", res.isSuccess)
            val body = res.getOrThrow()
            assertEquals("/tmp/akhterm-uploads/photo.jpg", body.path)
            assertEquals(4L, body.bytes)

            val recorded = server.takeRequest()
            assertEquals("POST", recorded.method)
            assertTrue(recorded.path!!.startsWith("/api/v2/panes/42/upload?"))
            assertTrue(recorded.path!!.contains("filename=photo.jpg"))
            assertTrue(recorded.path!!.contains("insert=1"))
            assertEquals("Bearer 0123456789abcdef0123456789abcdef", recorded.getHeader("Authorization"))
            assertEquals("photo.jpg", recorded.getHeader("X-Filename"))
            assertArrayEquals(payload, recorded.body.readByteArray())
        } finally {
            server.shutdown()
        }
    }
}
