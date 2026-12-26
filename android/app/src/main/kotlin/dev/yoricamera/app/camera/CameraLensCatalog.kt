package dev.yoricamera.app.camera

import android.graphics.SurfaceTexture
import android.hardware.camera2.CameraAccessException
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraManager
import android.hardware.camera2.CameraMetadata
import android.hardware.camera2.CaptureRequest
import android.hardware.camera2.params.StreamConfigurationMap
import android.media.CamcorderProfile
import android.media.MediaCodec
import android.media.MediaRecorder
import android.os.Build
import android.util.Log
import android.util.Range
import android.util.Size
import kotlin.math.abs

/**
 * Discovers Front, Back (standard), and optional Wide (physical or logical ultra-wide) lenses
 * along with each lens's real supported resolutions and 30/60 FPS capabilities (both Regular
 * and Constrained High-Speed Video paths for Xiaomi / MediaTek / Qualcomm HALs).
 */
object CameraLensCatalog {
    private const val TAG = "YoriLensCatalog"
    internal const val FPS_60_MAX_FRAME_DURATION_NS = 18_000_000L // ~55.5+ fps tolerance

    internal data class FpsPair(val lower: Int, val upper: Int)

    private data class Candidate(
        val cameraId: String,
        val facing: Int,
        val sensorOrientation: Int,
        val minFocalLength: Float,
        val map: StreamConfigurationMap,
        val fpsRanges: List<Range<Int>>,
        val zoomRatioRange: Range<Float>?,
        val supportsConstrainedHighSpeed: Boolean,
        val requiresSessionReconfigForFps: Boolean,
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

                val capabilities = chars.get(CameraCharacteristics.REQUEST_AVAILABLE_CAPABILITIES)
                val supportsHighSpeed = capabilities?.contains(
                    CameraMetadata.REQUEST_AVAILABLE_CAPABILITIES_CONSTRAINED_HIGH_SPEED_VIDEO,
                ) == true

                val requiresSessionReconfig = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
                    chars.availableSessionKeys?.any {
                        it.name == CaptureRequest.CONTROL_AE_TARGET_FPS_RANGE.name
                    } == true
                } else {
                    false
                }

                val hsSizesDesc = if (supportsHighSpeed) {
                    try {
                        map.highSpeedVideoSizes?.joinToString { "${it.width}x${it.height}" } ?: "none"
                    } catch (_: Exception) {
                        "err"
                    }
                } else {
                    "unsupported"
                }

                Log.i(
                    TAG,
                    "Camera id=$id facing=$facing aeRanges=$fpsRanges hsSizes=[$hsSizesDesc] sessionKeyFps=$requiresSessionReconfig",
                )

                candidates.add(
                    Candidate(
                        cameraId = id,
                        facing = facing,
                        sensorOrientation = sensorOrientation,
                        minFocalLength = minFocal,
                        map = map,
                        fpsRanges = fpsRanges,
                        zoomRatioRange = zoomRange,
                        supportsConstrainedHighSpeed = supportsHighSpeed,
                        requiresSessionReconfigForFps = requiresSessionReconfig,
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
            "Discovered lenses: " + result.joinToString { lens ->
                val capSummary = lens.supportedResolutions.joinToString { r ->
                    val caps = lens.fpsCapabilitiesByResolution[r].orEmpty()
                        .joinToString("/") { c -> "${c.fps}(${c.mode.name.first()}:${c.minFps}-${c.maxFps})" }
                    "${r.label}=[$caps]"
                }
                "${lens.type}(id=${lens.cameraId}, sensor=${lens.sensorOrientation}, wideZoom=${lens.wideZoomRatio}, $capSummary)"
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

        val regularPairs = candidate.fpsRanges.map { FpsPair(it.lower, it.upper) }
        val capsByRes = resolutions.associateWith { res ->
            val size = Size(res.width, res.height)
            val minDurationNs = queryMinFrameDurationNs(candidate.map, size)
            val highSpeedPairs = queryHighSpeedRangesForSize(candidate, size)
            val camcorderHighSpeed60 = hasCamcorderHighSpeed60(candidate.cameraId, res.width, res.height)

            resolveFpsCapabilities(
                width = res.width,
                height = res.height,
                regularFpsRanges = regularPairs,
                minFrameDurationNs = minDurationNs,
                highSpeedFpsRangesForSize = highSpeedPairs,
                hasCamcorderHighSpeed60 = camcorderHighSpeed60,
            )
        }

        val fpsByRes = capsByRes.mapValues { (_, caps) -> caps.map { it.fps } }

        return LensOption(
            type = type,
            cameraId = candidate.cameraId,
            sensorOrientation = candidate.sensorOrientation,
            isFrontFacing = candidate.facing == CameraCharacteristics.LENS_FACING_FRONT,
            supportedResolutions = resolutions,
            supportedFpsByResolution = fpsByRes,
            fpsRanges = candidate.fpsRanges,
            wideZoomRatio = wideZoomRatio,
            fpsCapabilitiesByResolution = capsByRes,
            requiresSessionReconfigForFps = candidate.requiresSessionReconfigForFps,
        )
    }

    private fun queryMinFrameDurationNs(map: StreamConfigurationMap, size: Size): Long {
        val candidates = listOf(
            MediaCodec::class.java,
            MediaRecorder::class.java,
            SurfaceTexture::class.java,
        )
        var bestPositive = Long.MAX_VALUE
        for (klass in candidates) {
            val dur = try {
                map.getOutputMinFrameDuration(klass, size)
            } catch (_: Exception) {
                0L
            }
            if (dur > 0L && dur < bestPositive) {
                bestPositive = dur
            }
        }
        return if (bestPositive == Long.MAX_VALUE) 0L else bestPositive
    }

    private fun queryHighSpeedRangesForSize(candidate: Candidate, size: Size): List<FpsPair> {
        if (!candidate.supportsConstrainedHighSpeed) return emptyList()
        return try {
            val hsSizes = candidate.map.highSpeedVideoSizes ?: return emptyList()
            if (hsSizes.none { it.width == size.width && it.height == size.height }) {
                return emptyList()
            }
            candidate.map.getHighSpeedVideoFpsRangesFor(size)
                ?.map { FpsPair(it.lower, it.upper) }
                ?: emptyList()
        } catch (_: Exception) {
            emptyList()
        }
    }

    @Suppress("DEPRECATION")
    private fun hasCamcorderHighSpeed60(cameraId: String, width: Int, height: Int): Boolean {
        val idInt = cameraId.toIntOrNull() ?: return false
        val quality = when {
            width == 1920 && height == 1080 -> CamcorderProfile.QUALITY_HIGH_SPEED_1080P
            width == 1280 && height == 720 -> CamcorderProfile.QUALITY_HIGH_SPEED_720P
            else -> return false
        }
        return try {
            if (!CamcorderProfile.hasProfile(idInt, quality)) return false
            val profile = CamcorderProfile.get(idInt, quality)
            profile != null &&
                profile.videoFrameWidth == width &&
                profile.videoFrameHeight == height &&
                profile.videoFrameRate >= 60
        } catch (_: Exception) {
            false
        }
    }

    /**
     * Pure-Kotlin 30/60fps capability resolver (unit-tested on JVM).
     *
     * Resolution priority for 60fps:
     * 1. Regular AE FPS range includes 60fps AND minFrameDuration <= 18ms (or 0) -> REGULAR.
     * 2. Constrained High-Speed Video supports this exact size at 60fps -> HIGH_SPEED.
     * 3. Regular AE FPS range includes 60fps at <= 1080p even when minFrameDuration conservatively
     *    reports 33ms (common on Xiaomi / MediaTek HALs) -> REGULAR.
     * 4. CamcorderProfile QUALITY_HIGH_SPEED_1080P/720P reports >= 60fps -> REGULAR fallback.
     */
    internal fun resolveFpsCapabilities(
        width: Int,
        height: Int,
        regularFpsRanges: List<FpsPair>,
        minFrameDurationNs: Long,
        highSpeedFpsRangesForSize: List<FpsPair>,
        hasCamcorderHighSpeed60: Boolean,
    ): List<FpsCapability> {
        val best30 = selectBestFpsPair(regularFpsRanges, 30)
        val out = mutableListOf(
            FpsCapability(
                fps = 30,
                minFps = best30.lower,
                maxFps = best30.upper,
                mode = FpsStreamMode.REGULAR,
            ),
        )

        val regular60Candidates = regularFpsRanges.filter { it.upper >= 58 }
        val highSpeed60Candidates = highSpeedFpsRangesForSize.filter { it.upper >= 58 }
        val minDurationAllows60 = minFrameDurationNs == 0L || minFrameDurationNs <= FPS_60_MAX_FRAME_DURATION_NS
        val isStandardVideoSize = width <= 1920 && height <= 1080

        val cap60 = when {
            regular60Candidates.isNotEmpty() && minDurationAllows60 -> {
                val chosen = selectBestFpsPair(regular60Candidates, 60)
                FpsCapability(60, chosen.lower, chosen.upper, FpsStreamMode.REGULAR)
            }
            highSpeed60Candidates.isNotEmpty() -> {
                val chosen = selectBestFpsPair(highSpeed60Candidates, 60)
                FpsCapability(60, chosen.lower, chosen.upper, FpsStreamMode.HIGH_SPEED)
            }
            regular60Candidates.isNotEmpty() && isStandardVideoSize -> {
                val chosen = selectBestFpsPair(regular60Candidates, 60)
                FpsCapability(60, chosen.lower, chosen.upper, FpsStreamMode.REGULAR)
            }
            hasCamcorderHighSpeed60 && isStandardVideoSize -> {
                FpsCapability(60, 60, 60, FpsStreamMode.REGULAR)
            }
            else -> null
        }

        if (cap60 != null) {
            out.add(cap60)
        }
        return out
    }

    internal fun selectBestFpsPair(ranges: List<FpsPair>, targetFps: Int): FpsPair {
        if (ranges.isEmpty()) return FpsPair(targetFps, targetFps)

        // Prefer fixed [target, target] for steady low-latency webcam cadence.
        ranges.firstOrNull { it.lower == targetFps && it.upper == targetFps }?.let { return it }

        // Next prefer ranges whose upper matches targetFps and lower is as high as possible.
        ranges.filter { it.upper == targetFps }
            .maxByOrNull { it.lower }
            ?.let { return it }

        // Next prefer ranges containing targetFps with narrowest span.
        ranges.filter { targetFps in it.lower..it.upper }
            .minByOrNull { it.upper - it.lower }
            ?.let { return it }

        return ranges.minByOrNull { abs(it.upper - targetFps) } ?: FpsPair(30, 30)
    }

    fun selectBestFpsRange(ranges: List<Range<Int>>, targetFps: Int): Range<Int> {
        val pair = selectBestFpsPair(ranges.map { FpsPair(it.lower, it.upper) }, targetFps)
        return Range(pair.lower, pair.upper)
    }
}
