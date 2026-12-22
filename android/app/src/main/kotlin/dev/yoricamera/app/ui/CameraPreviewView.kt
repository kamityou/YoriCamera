package dev.yoricamera.app.ui

import android.graphics.Matrix
import android.graphics.RectF
import android.graphics.SurfaceTexture
import android.view.Surface
import android.view.TextureView
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.viewinterop.AndroidView

/**
 * Full-bleed Camera2 live preview backed by TextureView with aspect-preserving CENTER_CROP
 * transform across all 4 display rotations (Portrait / Landscape / Reverse Landscape / Upside-down).
 */
@Composable
fun CameraPreviewView(
    bufferWidth: Int,
    bufferHeight: Int,
    sensorOrientation: Int,
    displaySurfaceRotation: Int,
    onSurfaceAvailable: (SurfaceTexture) -> Unit,
    onSurfaceDestroyed: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val transformState = remember { PreviewTransformState() }
    transformState.bufferWidth = bufferWidth
    transformState.bufferHeight = bufferHeight
    transformState.sensorOrientation = sensorOrientation
    transformState.displaySurfaceRotation = displaySurfaceRotation

    AndroidView(
        modifier = modifier.fillMaxSize(),
        factory = { context ->
            TextureView(context).apply {
                surfaceTextureListener = object : TextureView.SurfaceTextureListener {
                    override fun onSurfaceTextureAvailable(
                        surface: SurfaceTexture,
                        width: Int,
                        height: Int,
                    ) {
                        transformState.viewWidth = width
                        transformState.viewHeight = height
                        applyCenterCropTransform(this@apply, transformState)
                        onSurfaceAvailable(surface)
                    }

                    override fun onSurfaceTextureSizeChanged(
                        surface: SurfaceTexture,
                        width: Int,
                        height: Int,
                    ) {
                        transformState.viewWidth = width
                        transformState.viewHeight = height
                        applyCenterCropTransform(this@apply, transformState)
                    }

                    override fun onSurfaceTextureDestroyed(surface: SurfaceTexture): Boolean {
                        onSurfaceDestroyed()
                        return true
                    }

                    override fun onSurfaceTextureUpdated(surface: SurfaceTexture) = Unit
                }
            }
        },
        update = { textureView ->
            if (textureView.width > 0 && textureView.height > 0) {
                transformState.viewWidth = textureView.width
                transformState.viewHeight = textureView.height
                applyCenterCropTransform(textureView, transformState)
            }
        },
    )
}

private class PreviewTransformState {
    var viewWidth: Int = 0
    var viewHeight: Int = 0
    var bufferWidth: Int = 1920
    var bufferHeight: Int = 1080
    var sensorOrientation: Int = 90
    var displaySurfaceRotation: Int = Surface.ROTATION_0
}

private fun applyCenterCropTransform(view: TextureView, state: PreviewTransformState) {
    val vw = state.viewWidth
    val vh = state.viewHeight
    val bw = state.bufferWidth
    val bh = state.bufferHeight
    if (vw <= 0 || vh <= 0 || bw <= 0 || bh <= 0) return

    val matrix = Matrix()
    val viewRect = RectF(0f, 0f, vw.toFloat(), vh.toFloat())
    val isSensorSwapped = (state.sensorOrientation == 90 || state.sensorOrientation == 270)
    val naturalW = if (isSensorSwapped) bh.toFloat() else bw.toFloat()
    val naturalH = if (isSensorSwapped) bw.toFloat() else bh.toFloat()
    val bufferRect = RectF(0f, 0f, naturalW, naturalH)

    val centerX = viewRect.centerX()
    val centerY = viewRect.centerY()

    bufferRect.offset(centerX - bufferRect.centerX(), centerY - bufferRect.centerY())
    matrix.setRectToRect(viewRect, bufferRect, Matrix.ScaleToFit.FILL)

    when (state.displaySurfaceRotation) {
        Surface.ROTATION_90, Surface.ROTATION_270 -> {
            val scale = maxOf(vh.toFloat() / naturalW, vw.toFloat() / naturalH)
            matrix.postScale(scale, scale, centerX, centerY)
            matrix.postRotate((90 * (state.displaySurfaceRotation - 2)).toFloat(), centerX, centerY)
        }
        Surface.ROTATION_180 -> {
            val scale = maxOf(vw.toFloat() / naturalW, vh.toFloat() / naturalH)
            matrix.postScale(scale, scale, centerX, centerY)
            matrix.postRotate(180f, centerX, centerY)
        }
        else -> {
            val scale = maxOf(vw.toFloat() / naturalW, vh.toFloat() / naturalH)
            matrix.postScale(scale, scale, centerX, centerY)
        }
    }

    view.setTransform(matrix)
}
