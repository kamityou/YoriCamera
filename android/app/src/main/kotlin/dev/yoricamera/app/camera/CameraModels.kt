package dev.yoricamera.app.camera

import android.util.Range

enum class LensType(val label: String) {
    FRONT("前面"),
    BACK("背面"),
    WIDE("広角"),
}

data class ResolutionOption(
    val width: Int,
    val height: Int,
    val label: String,
) {
    companion object {
        val HD_720P = ResolutionOption(1280, 720, "720p")
        val FHD_1080P = ResolutionOption(1920, 1080, "1080p")
        val STANDARD_PRESETS = listOf(HD_720P, FHD_1080P)
    }
}

enum class BitratePreset(val bps: Int, val label: String, val shortLabel: String) {
    MBPS_2(2_000_000, "2 Mbps", "2M"),
    MBPS_4(4_000_000, "4 Mbps", "4M"),
    MBPS_8(8_000_000, "8 Mbps", "8M"),
}

enum class FpsStreamMode {
    REGULAR,
    MTK_HFPS,
    HIGH_SPEED,
}

data class FpsCapability(
    val fps: Int,
    val minFps: Int,
    val maxFps: Int,
    val mode: FpsStreamMode,
) {
    fun toRange(): Range<Int> = Range(minFps, maxFps)
}

data class LensOption(
    val type: LensType,
    val cameraId: String,
    val sensorOrientation: Int,
    val isFrontFacing: Boolean,
    val supportedResolutions: List<ResolutionOption>,
    val supportedFpsByResolution: Map<ResolutionOption, List<Int>>,
    val fpsRanges: List<Range<Int>>,
    val wideZoomRatio: Float? = null,
    val fpsCapabilitiesByResolution: Map<ResolutionOption, List<FpsCapability>> = emptyMap(),
    val requiresSessionReconfigForFps: Boolean = false,
) {
    fun supportedFpsFor(resolution: ResolutionOption): List<Int> {
        return supportedFpsByResolution[resolution] ?: listOf(30)
    }

    fun capabilityFor(resolution: ResolutionOption, fps: Int): FpsCapability? {
        return fpsCapabilitiesByResolution[resolution]?.firstOrNull { it.fps == fps }
    }
}

data class CameraUiState(
    val availableLenses: List<LensOption> = emptyList(),
    val selectedLens: LensOption? = null,
    val selectedResolution: ResolutionOption = ResolutionOption.FHD_1080P,
    val selectedFps: Int = 30,
    val selectedBitrate: BitratePreset = BitratePreset.MBPS_4,
    val isPcConnected: Boolean = false,
    val isStreaming: Boolean = false,
    val actualFps: Int = 0,
    val isReconfiguring: Boolean = false,
    val errorMessage: String? = null,
) {
    val availableResolutions: List<ResolutionOption>
        get() = selectedLens?.supportedResolutions ?: listOf(selectedResolution)

    val availableFps: List<Int>
        get() = selectedLens?.supportedFpsFor(selectedResolution) ?: listOf(30)
}
