package dev.yoricamera.app.camera

import android.content.Context

data class SavedCameraSettings(
    val lensType: LensType? = null,
    val resolutionLabel: String? = null,
    val fps: Int? = null,
    val bitrate: BitratePreset? = null,
)

class CameraSettingsStore(context: Context) {
    private val prefs = context.applicationContext.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)

    fun load(): SavedCameraSettings {
        val lensName = prefs.getString(KEY_LENS, null)
        val resLabel = prefs.getString(KEY_RESOLUTION, null)
        val fps = prefs.getInt(KEY_FPS, -1).takeIf { it > 0 }
        val bitrateName = prefs.getString(KEY_BITRATE, null)

        return SavedCameraSettings(
            lensType = lensName?.let { name -> LensType.entries.firstOrNull { it.name == name } },
            resolutionLabel = resLabel,
            fps = fps,
            bitrate = bitrateName?.let { name -> BitratePreset.entries.firstOrNull { it.name == name } },
        )
    }

    fun save(
        lensType: LensType?,
        resolution: ResolutionOption,
        fps: Int,
        bitrate: BitratePreset,
    ) {
        prefs.edit()
            .apply {
                if (lensType != null) putString(KEY_LENS, lensType.name)
                putString(KEY_RESOLUTION, resolution.label)
                putInt(KEY_FPS, fps)
                putString(KEY_BITRATE, bitrate.name)
            }
            .apply()
    }

    private companion object {
        const val PREFS_NAME = "yoricamera_prefs"
        const val KEY_LENS = "lens_type"
        const val KEY_RESOLUTION = "resolution_label"
        const val KEY_FPS = "fps"
        const val KEY_BITRATE = "bitrate"
    }
}
