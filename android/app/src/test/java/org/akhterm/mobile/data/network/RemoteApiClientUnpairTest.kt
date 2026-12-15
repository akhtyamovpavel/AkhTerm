package org.akhterm.mobile.data.network

import kotlinx.coroutines.test.runTest
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okhttp3.mockwebserver.SocketPolicy
import org.akhterm.mobile.data.model.PairedCredentials
import org.junit.Assert.assertTrue
import org.junit.Test

class RemoteApiClientUnpairTest {

    @Test
    fun unpairFailsFastWhenServerNeverResponds() = runTest {
        val server = MockWebServer()
        server.enqueue(MockResponse().setSocketPolicy(SocketPolicy.NO_RESPONSE))
        server.start()
        try {
            val client = RemoteApiClient()
            val creds = PairedCredentials(
                baseUrl = server.url("/").toString().trimEnd('/'),
                deviceId = "dev-1",
                token = "0123456789abcdef0123456789abcdef",
                hostName = "laptop",
            )
            val startMs = System.currentTimeMillis()
            val result = client.unpair(creds)
            val elapsedMs = System.currentTimeMillis() - startMs

            assertTrue("Expected unpair to fail on unresponsive server", result.isFailure)
            assertTrue("Expected fast timeout (< 5000ms), took ${elapsedMs}ms", elapsedMs < 5_000L)
        } finally {
            server.shutdown()
        }
    }
}
