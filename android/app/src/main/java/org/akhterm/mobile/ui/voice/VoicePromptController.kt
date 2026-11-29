package org.akhterm.mobile.ui.voice

import android.app.Activity
import android.content.Intent
import android.speech.RecognizerIntent
import java.util.Locale

/**
 * Helper for building speech-recognition intents and merging voice transcripts
 * into the pane prompt composer.
 */
object VoicePromptController {
    fun buildSpeechIntent(promptLabel: String, locale: Locale = Locale.getDefault()): Intent {
        return Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH).apply {
            putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
            putExtra(RecognizerIntent.EXTRA_LANGUAGE, locale)
            putExtra(RecognizerIntent.EXTRA_PROMPT, promptLabel)
        }
    }

    fun extractSpokenText(resultCode: Int, data: Intent?): String? {
        if (resultCode != Activity.RESULT_OK) return null
        val matches = data?.getStringArrayListExtra(RecognizerIntent.EXTRA_RESULTS)
        return matches?.firstOrNull()?.trim()?.takeIf { it.isNotEmpty() }
    }

    fun appendSpokenPrompt(existing: String, spoken: String?): String {
        val clean = spoken?.trim().orEmpty()
        if (clean.isEmpty()) return existing
        return if (existing.isBlank()) clean else "${existing.trimEnd()} $clean"
    }
}
