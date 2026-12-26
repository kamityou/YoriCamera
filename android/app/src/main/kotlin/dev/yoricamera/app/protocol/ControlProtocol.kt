package dev.yoricamera.app.protocol

import dev.yoricamera.app.camera.BitratePreset
import dev.yoricamera.app.camera.CameraUiState
import dev.yoricamera.app.camera.LensType

/**
 * Pure Kotlin NDJSON codec for `yoricamera_ctrl` (Single Source of Truth: docs/protocol.md §4).
 * Zero external JSON dependencies so JVM unit tests behave identically to Android runtime.
 */
object ControlProtocol {
    const val CTRL_SOCKET_NAME = "yoricamera_ctrl"
    const val MAX_LINE_BYTES = 65_536

    sealed interface Command {
        data object GetState : Command
        data class Set(
            val lens: LensType? = null,
            val resolutionLabel: String? = null,
            val fps: Int? = null,
            val bitrate: BitratePreset? = null,
        ) : Command
    }

    fun lensToWire(type: LensType): String = when (type) {
        LensType.FRONT -> "front"
        LensType.BACK -> "back"
        LensType.WIDE -> "wide"
    }

    fun lensFromWire(value: String): LensType? = when (value.lowercase()) {
        "front" -> LensType.FRONT
        "back" -> LensType.BACK
        "wide" -> LensType.WIDE
        else -> null
    }

    fun bitrateFromMbps(mbps: Int): BitratePreset? = when (mbps) {
        2 -> BitratePreset.MBPS_2
        4 -> BitratePreset.MBPS_4
        8 -> BitratePreset.MBPS_8
        else -> null
    }

    fun bitrateToMbps(preset: BitratePreset): Int = preset.bps / 1_000_000

    fun encodeStateJson(state: CameraUiState): String {
        val sb = StringBuilder(256)
        sb.append("{\"type\":\"state\"")

        sb.append(",\"lens\":")
        val selLens = state.selectedLens
        if (selLens != null) {
            sb.append('"').append(lensToWire(selLens.type)).append('"')
        } else {
            sb.append("null")
        }

        sb.append(",\"available_lenses\":[")
        state.availableLenses.forEachIndexed { idx, lens ->
            if (idx > 0) sb.append(',')
            sb.append('"').append(lensToWire(lens.type)).append('"')
        }
        sb.append(']')

        sb.append(",\"resolution\":\"").append(escapeJson(state.selectedResolution.label)).append('"')
        sb.append(",\"width\":").append(state.selectedResolution.width)
        sb.append(",\"height\":").append(state.selectedResolution.height)

        sb.append(",\"available_resolutions\":[")
        state.availableResolutions.forEachIndexed { idx, res ->
            if (idx > 0) sb.append(',')
            sb.append('"').append(escapeJson(res.label)).append('"')
        }
        sb.append(']')

        sb.append(",\"fps\":").append(state.selectedFps)
        sb.append(",\"available_fps\":[")
        state.availableFps.forEachIndexed { idx, f ->
            if (idx > 0) sb.append(',')
            sb.append(f)
        }
        sb.append(']')

        sb.append(",\"bitrate_mbps\":").append(bitrateToMbps(state.selectedBitrate))
        sb.append(",\"actual_fps\":").append(state.actualFps)
        sb.append(",\"streaming\":").append(state.isStreaming)
        sb.append('}')
        return sb.toString()
    }

    fun encodeErrorJson(message: String): String {
        return "{\"type\":\"error\",\"message\":\"${escapeJson(message)}\"}"
    }

    fun parseCommand(line: String): Command? {
        val trimmed = line.trim()
        if (!trimmed.startsWith("{") || !trimmed.endsWith("}")) return null
        val type = extractStringField(trimmed, "type") ?: return null
        return when (type) {
            "get_state" -> Command.GetState
            "set" -> {
                val lens = extractStringField(trimmed, "lens")?.let(::lensFromWire)
                val resolution = extractStringField(trimmed, "resolution")
                val fps = extractIntField(trimmed, "fps")
                val bitrate = extractIntField(trimmed, "bitrate_mbps")?.let(::bitrateFromMbps)
                if (lens == null && resolution == null && fps == null && bitrate == null) {
                    null
                } else {
                    Command.Set(
                        lens = lens,
                        resolutionLabel = resolution,
                        fps = fps,
                        bitrate = bitrate,
                    )
                }
            }
            else -> null
        }
    }

    private fun extractStringField(json: String, key: String): String? {
        val pattern = Regex("\"${Regex.escape(key)}\"\\s*:\\s*\"([^\"]*)\"")
        return pattern.find(json)?.groupValues?.getOrNull(1)
    }

    private fun extractIntField(json: String, key: String): Int? {
        val pattern = Regex("\"${Regex.escape(key)}\"\\s*:\\s*(-?\\d+)")
        return pattern.find(json)?.groupValues?.getOrNull(1)?.toIntOrNull()
    }

    private fun escapeJson(s: String): String {
        val sb = StringBuilder(s.length)
        for (ch in s) {
            when (ch) {
                '\\' -> sb.append("\\\\")
                '"' -> sb.append("\\\"")
                '\n' -> sb.append("\\n")
                '\r' -> sb.append("\\r")
                '\t' -> sb.append("\\t")
                else -> sb.append(ch)
            }
        }
        return sb.toString()
    }
}
