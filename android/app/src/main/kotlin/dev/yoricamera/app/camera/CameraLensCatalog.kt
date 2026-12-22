package dev.yoricamera.app.camera

import android.graphics.SurfaceTexture
import android.hardware.camera2.CameraAccessException
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraManager
import android.hardware.camera2.params.StreamConfigurationMap
import android.media.MediaCodec
import android.os.Build
import android.util.Log
import android.util.Range
import android.util.Size
import kotlin.math.abs

/**
 * Discovers Front, Back (standard), and optional Wide (physical or logical ultra-wide) lenses
 * along with each lens's real supported resolutions and 30/60 FPS capabilities.
 */
object CameraLensCatalog {
    private const val TAG = "YoriLensCatalog"
    private const val FPS_60_MAX_FRAME_DURATION_NS = 17_500_000L // ~57.1+ fps tolerance

    private data class Candidate(
        val cameraId: String,
        val facing: Int,
        val sensorOrientation: Int,
        val minFocalLength: Float,
        val map: StreamConfigurationMap,
        val fpsRanges: List<Range<Int>>,
        val zoomRatioRange: Range<Float>?,
    )

    fun discover(cameraManager: CameraManager): List<LensOption> {
        val candidates = mutableListOf<Candidate>()
        val ids = try {
            cameraManager.cameraIdList
        } catch (e: CameraAccessException) {
            Log.e(TAG, "Failed to query cameraIdList", e)
            return emptyList()
        }

        for (id in ids) {
            try {
                val chars = cameraManager.getCameraCharacteristics(id)
                val facing = chars.get(CameraCharacteristics.LENS_FACING) ?: continue
                if (facing != CameraCharacteristics.LENS_FACING_BACK &&
                    facing != CameraCharacteristics.LENS_FACING_FRONT
                ) {
                    continue
                }

                val map = chars.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP) ?: continue
                val codecSizes = map.getOutputSizes(MediaCodec::class.java)
                val previewSizes = map.getOutputSizes(SurfaceTexture::class.java)
                if (codecSizes.isNullOrEmpty() || previewSizes.isNullOrEmpty()) continue

                val sensorOrientation = chars.get(CameraCharacteristics.SENSOR_ORIENTATION) ?: 90
                val focalLengths = chars.get(CameraCharacteristics.LENS_INFO_AVAILABLE_FOCAL_LENGTHS)
                val minFocal = focalLengths?.minOrNull() ?: Float.MAX_VALUE
                val fpsRanges = chars.get(CameraCharacteristics.CONTROL_AE_AVAILABLE_TARGET_FPS_RANGES)
                    ?.toList()
                    ?: listOf(Range(30, 30))

                val zoomRange = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                    chars.get(CameraCharacteristics.CONTROL_ZOOM_RATIO_RANGE)
                } else {
                    null
                }

                candidates.add(
                    Candidate(
                        cameraId = id,
                        facing = facing,
                        sensorOrientation = sensorOrientation,
                        minFocalLength = minFocal,
                        map = map,
                        fpsRanges = fpsRanges,
                        zoomRatioRange = zoomRange,
                    ),
                )
            } catch (e: Exception) {
                Log.w(TAG, "Skipping cameraId=$id due to error: ${e.message}")
            }
        }

        val result = mutableListOf<LensOption>()

        val frontCandidate = candidates.firstOrNull { it.facing == CameraCharacteristics.LENS_FACING_FRONT }
        if (frontCandidate != null) {
            result.add(buildLensOption(LensType.FRONT, frontCandidate, wideZoomRatio = null))
        }

        val backCandidates = candidates.filter { it.facing == CameraCharacteristics.LENS_FACING_BACK }
        if (backCandidates.isNotEmpty()) {
            // Standard back camera is typically cameraId "0", or the first back camera with normal focal length.
            val mainBack = backCandidates.firstOrNull { it.cameraId == "0" } ?: backCandidates.first()
            result.add(buildLensOption(LensType.BACK, mainBack, wideZoomRatio = null))

            // Detect Wide lens:
            // 1) Separate top-level back camera with significantly shorter focal length (< 80% of main).
            val physicalWide = backCandidates
                .filter { it.cameraId != mainBack.cameraId }
                .filter { it.minFocalLength < mainBack.minFocalLength * 0.80f }
                .minByOrNull { it.minFocalLength }

            if (physicalWide != null) {
                result.add(buildLensOption(LensType.WIDE, physicalWide, wideZoomRatio = null))
            } else {
                // 2) Logical multi-camera ultra-wide exposed via CONTROL_ZOOM_RATIO_RANGE < 1.0 (API 30+).
                val zoomRange = mainBack.zoomRatioRange
                if (zoomRange != null && zoomRange.lower <= 0.75f) {
                    val targetWideZoom = zoomRange.lower.coerceIn(0.5f, 0.75f)
                    result.add(buildLensOption(LensType.WIDE, mainBack, wideZoomRatio = targetWideZoom))
                }
            }
        }

        Log.i(
            TAG,
            "Discovered lenses: " + result.joinToString {
                "${it.type}(id=${it.cameraId}, sensor=${it.sensorOrientation}, wideZoom=${it.wideZoomRatio}, res=${it.supportedResolutions.map { r -> r.label }})"
            },
        )
        return result
    }

    private fun buildLensOption(
        type: LensType,
        candidate: Candidate,
        wideZoomRatio: Float?,
    ): LensOption {
        val codecSizes = candidate.map.getOutputSizes(MediaCodec::class.java).orEmpty().toList()
        val previewSizes = candidate.map.getOutputSizes(SurfaceTexture::class.java).orEmpty().toSet()
        val commonSizes = codecSizes.filter { size ->
            size in previewSizes && size.width % 2 == 0 && size.height % 2 == 0
        }.ifEmpty {
            codecSizes.filter { it.width % 2 == 0 && it.height % 2 == 0 }
        }

        val resolutions = mutableListOf<ResolutionOption>()
        for (preset in ResolutionOption.STANDARD_PRESETS) {
            if (commonSizes.any { it.width == preset.width && it.height == preset.height }) {
                resolutions.add(preset)
            }
        }

        if (resolutions.isEmpty() && commonSizes.isNotEmpty()) {
            // Fallback: pick closest supported resolution to 1280x720 (preferring <= 1920x1080).
            val capped = commonSizes.filter { it.width <= 1920 && it.height <= 1080 }.ifEmpty { commonSizes }
            val fallback = capped.minByOrNull { abs(it.width * it.height - 1280 * 720) } ?: capped.first()
            resolutions.add(
                ResolutionOption(
                    width = fallback.width,
                    height = fallback.height,
                    label = "${fallback.height}p",
                ),
            )
        }

        val fpsByRes = resolutions.associateWith { res ->
            supportedFpsForSize(candidate.map, candidate.fpsRanges, Size(res.width, res.height))
        }

        return LensOption(
            type = type,
            cameraId = candidate.cameraId,
            sensorOrientation = candidate.sensorOrientation,
            isFrontFacing = candidate.facing == CameraCharacteristics.LENS_FACING_FRONT,
            supportedResolutions = resolutions,
            supportedFpsByResolution = fpsByRes,
            fpsRanges = candidate.fpsRanges,
            wideZoomRatio = wideZoomRatio,
        )
    }

    private fun supportedFpsForSize(
        map: StreamConfigurationMap,
        fpsRanges: List<Range<Int>>,
        size: Size,
    ): List<Int> {
        val out = mutableListOf(30)
        val has60Range = fpsRanges.any { it.upper >= 58 }
        if (has60Range) {
            val minDurationNs = try {
                map.getOutputMinFrameDuration(MediaCodec::class.java, size)
            } catch (_: Exception) {
                0L
            }
            if (minDurationNs == 0L || minDurationNs <= FPS_60_MAX_FRAME_DURATION_NS) {
                out.add(60)
            }
        }
        return out
    }

    fun selectBestFpsRange(ranges: List<Range<Int>>, targetFps: Int): Range<Int> {
        if (ranges.isEmpty()) return Range(targetFps, targetFps)

        // Prefer fixed [target, target] for steady low-latency webcam cadence.
        ranges.firstOrNull { it.lower == targetFps && it.upper == targetFps }?.let { return it }

        // Next prefer ranges whose upper matches targetFps and lower is as high as possible.
        ranges.filter { it.upper == targetFps }
            .maxByOrNull { it.lower }
            ?.let { return it }

        // Next prefer ranges containing targetFps.
        ranges.filter { targetFps in it.lower..it.upper }
            .minByOrNull { it.upper - it.lower }
            ?.let { return it }

        return ranges.minByOrNull { abs(it.upper - targetFps) } ?: Range(30, 30)
    }
}
