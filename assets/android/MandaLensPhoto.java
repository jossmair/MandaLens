package com.genymobile.scrcpy;

import com.genymobile.scrcpy.wrappers.ServiceManager;

import android.graphics.ImageFormat;
import android.hardware.camera2.CameraCaptureSession;
import android.hardware.camera2.CameraCharacteristics;
import android.hardware.camera2.CameraDevice;
import android.hardware.camera2.CameraManager;
import android.hardware.camera2.CameraMetadata;
import android.hardware.camera2.CaptureFailure;
import android.hardware.camera2.CaptureRequest;
import android.hardware.camera2.CaptureResult;
import android.hardware.camera2.TotalCaptureResult;
import android.hardware.camera2.params.OutputConfiguration;
import android.hardware.camera2.params.SessionConfiguration;
import android.hardware.camera2.params.StreamConfigurationMap;
import android.media.Image;
import android.media.ImageReader;
import android.os.Handler;
import android.os.HandlerThread;
import android.os.Looper;
import android.util.Log;
import android.util.Size;

import java.io.FileOutputStream;
import java.io.IOException;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.Comparator;
import java.util.List;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.TimeUnit;

/** Take a Camera2 still with the same USB shell permissions as scrcpy's camera. */
public final class MandaLensPhoto {
    private static final String TAG = "MandaLensPhoto";
    private static final long MAX_PIXELS = 64_000_000;
    private static final int MAX_BYTES = 48 * 1024 * 1024;

    private MandaLensPhoto() {}

    public static void main(String[] args) {
        try {
            if (args.length != 3 || !args[2].matches("/data/local/tmp/mandalens-photo-[a-z0-9-]+\\.jpg")) {
                throw new IllegalArgumentException("Invalid temporary JPEG path");
            }
            byte[] jpeg = photograph(args);
            try (FileOutputStream output = new FileOutputStream(args[2])) {
                output.write(jpeg);
            }
        } catch (Exception error) {
            Log.e(TAG, "JPEG capture failed", error);
            System.err.println("Camera2: " + error);
            System.exit(1);
        }
        System.exit(0);
    }

    private static byte[] photograph(String[] args) throws Exception {
        if (!"front".equals(args[0]) && !"back".equals(args[0])) {
            throw new IllegalArgumentException("Expected back/front and focus");
        }
        Focus focus = Focus.parse(args[1]);
        int facing = "front".equals(args[0]) ? CameraCharacteristics.LENS_FACING_FRONT : CameraCharacteristics.LENS_FACING_BACK;
        if (Looper.myLooper() == null) {
            Looper.prepare();
        }
        Workarounds.apply();
        CameraManager manager = ServiceManager.getCameraManager();
        for (String id : manager.getCameraIdList()) {
            CameraCharacteristics characteristics = manager.getCameraCharacteristics(id);
            if (Integer.valueOf(facing).equals(characteristics.get(CameraCharacteristics.LENS_FACING))) {
                return photograph(manager, id, characteristics, focus);
            }
        }
        throw new IOException("Camera unavailable");
    }

    private static byte[] photograph(CameraManager manager, String id, CameraCharacteristics camera, Focus focus) throws Exception {
        List<StillSize> sizes = new ArrayList<>();
        collectSizes(sizes, camera.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP), false);
        collectSizes(sizes, camera.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP_MAXIMUM_RESOLUTION), true);
        sizes.sort(Comparator.comparingLong(StillSize::pixels).reversed());
        if (sizes.isEmpty()) {
            throw new IOException("No JPEG size");
        }
        List<StillSize> attempts = new ArrayList<>(sizes.subList(0, Math.min(3, sizes.size())));
        sizes.stream().filter(size -> !size.maximum && !attempts.contains(size)).findFirst().ifPresent(attempts::add);
        HandlerThread thread = new HandlerThread("mandalens-still");
        thread.start();
        Handler handler = new Handler(thread.getLooper());
        try {
            CameraDevice device = open(manager, id, handler);
            try (CameraDevice opened = device) {
                Exception failure = null;
                for (StillSize size : attempts) {
                    try {
                        byte[] jpeg = capture(opened, camera, size, focus, handler);
                        Log.i(TAG, "JPEG " + size.size + ", maximum sensor mode: " + size.maximum);
                        return jpeg;
                    } catch (Exception error) {
                        Log.w(TAG, "Could not capture JPEG " + size.size, error);
                        failure = error;
                    }
                }
                throw new IOException("Still capture failed", failure);
            }
        } finally {
            thread.quitSafely();
        }
    }

    private static void collectSizes(List<StillSize> candidates, StreamConfigurationMap map, boolean maximum) {
        if (map == null) {
            return;
        }
        for (Size[] list : new Size[][] {map.getOutputSizes(ImageFormat.JPEG), map.getHighResolutionOutputSizes(ImageFormat.JPEG)}) {
            if (list == null) {
                continue;
            }
            for (Size size : list) {
                StillSize candidate = new StillSize(size, maximum);
                if (candidate.pixels() <= MAX_PIXELS && candidates.stream().noneMatch(item -> item.maximum == maximum && item.size.equals(size))) {
                    candidates.add(candidate);
                }
            }
        }
    }

    private static CameraDevice open(CameraManager manager, String id, Handler handler) throws Exception {
        CompletableFuture<CameraDevice> result = new CompletableFuture<>();
        manager.openCamera(id, new CameraDevice.StateCallback() {
            @Override
            public void onOpened(CameraDevice camera) {
                if (!result.complete(camera)) {
                    camera.close();
                }
            }

            @Override
            public void onDisconnected(CameraDevice camera) {
                camera.close();
                result.completeExceptionally(new IOException("Camera disconnected"));
            }

            @Override
            public void onError(CameraDevice camera, int error) {
                camera.close();
                result.completeExceptionally(new IOException("Camera error " + error));
            }
        }, handler);
        try {
            return result.get(4, TimeUnit.SECONDS);
        } finally {
            result.cancel(false);
        }
    }

    private static byte[] capture(CameraDevice device, CameraCharacteristics camera, StillSize size, Focus focus, Handler handler)
            throws Exception {
        try (ImageReader reader = ImageReader.newInstance(size.size.getWidth(), size.size.getHeight(), ImageFormat.JPEG, 1)) {
            OutputConfiguration output = new OutputConfiguration(reader.getSurface());
            if (size.maximum) {
                output.addSensorPixelModeUsed(CameraMetadata.SENSOR_PIXEL_MODE_MAXIMUM_RESOLUTION);
            }
            CompletableFuture<CameraCaptureSession> ready = new CompletableFuture<>();
            SessionConfiguration configuration = new SessionConfiguration(
                    SessionConfiguration.SESSION_REGULAR, Collections.singletonList(output), handler::post, new CameraCaptureSession.StateCallback() {
                        @Override
                        public void onConfigured(CameraCaptureSession session) {
                            if (!ready.complete(session)) {
                                session.close();
                            }
                        }

                        @Override
                        public void onConfigureFailed(CameraCaptureSession session) {
                            session.close();
                            ready.completeExceptionally(new IOException("JPEG session unsupported"));
                        }
                    });
            device.createCaptureSession(configuration);
            CameraCaptureSession active;
            try {
                active = ready.get(3, TimeUnit.SECONDS);
            } finally {
                ready.cancel(false);
            }
            try (CameraCaptureSession session = active) {
                CaptureRequest.Builder request = device.createCaptureRequest(CameraDevice.TEMPLATE_STILL_CAPTURE);
                request.addTarget(reader.getSurface());
                request.set(CaptureRequest.JPEG_QUALITY, (byte) 97);
                request.set(CaptureRequest.JPEG_ORIENTATION, 0);
                if (size.maximum) {
                    request.set(CaptureRequest.SENSOR_PIXEL_MODE, CameraMetadata.SENSOR_PIXEL_MODE_MAXIMUM_RESOLUTION);
                }
                int[] modes = camera.get(CameraCharacteristics.CONTROL_AF_AVAILABLE_MODES);
                Float minimum = camera.get(CameraCharacteristics.LENS_INFO_MINIMUM_FOCUS_DISTANCE);
                Float distance = null;
                if (Float.isFinite(focus.value) && minimum != null && minimum > 0 && hasMode(modes, CaptureRequest.CONTROL_AF_MODE_OFF)) {
                    distance = focus.distance(minimum);
                    request.set(CaptureRequest.CONTROL_AF_MODE, CaptureRequest.CONTROL_AF_MODE_OFF);
                    request.set(CaptureRequest.LENS_FOCUS_DISTANCE, distance);
                } else if (hasMode(modes, CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_PICTURE)) {
                    request.set(CaptureRequest.CONTROL_AF_MODE, CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_PICTURE);
                }
                CaptureRequest shot = request.build();
                Shot result = captureJpeg(session, reader, shot, handler);
                if (distance != null && !result.matchesFocus(distance)) {
                    result = captureJpeg(session, reader, shot, handler);
                    if (!result.matchesFocus(distance)) {
                        throw new IOException("Lens did not reach requested focus");
                    }
                }
                Log.i(TAG, "Focus requested: " + distance + ", reported: " + result.distance);
                return result.jpeg;
            }
        }
    }

    private static Shot captureJpeg(CameraCaptureSession session, ImageReader reader, CaptureRequest request, Handler handler) throws Exception {
        CompletableFuture<byte[]> jpeg = new CompletableFuture<>();
        CompletableFuture<TotalCaptureResult> metadata = new CompletableFuture<>();
        reader.setOnImageAvailableListener(source -> {
            try (Image image = source.acquireNextImage()) {
                if (image != null) {
                    ByteBuffer buffer = image.getPlanes()[0].getBuffer();
                    if (buffer.remaining() > MAX_BYTES) {
                        jpeg.completeExceptionally(new IOException("JPEG size exceeds budget"));
                        return;
                    }
                    byte[] bytes = new byte[buffer.remaining()];
                    buffer.get(bytes);
                    jpeg.complete(bytes);
                }
            } catch (RuntimeException error) {
                jpeg.completeExceptionally(error);
            }
        }, handler);
        session.capture(request, new CameraCaptureSession.CaptureCallback() {
            @Override
            public void onCaptureCompleted(CameraCaptureSession session, CaptureRequest request, TotalCaptureResult result) {
                metadata.complete(result);
            }

            @Override
            public void onCaptureFailed(CameraCaptureSession session, CaptureRequest request, CaptureFailure failure) {
                jpeg.completeExceptionally(new IOException("Could not capture JPEG"));
            }
        }, handler);
        try {
            byte[] bytes = jpeg.get(6, TimeUnit.SECONDS);
            return new Shot(bytes, metadata.get(1, TimeUnit.SECONDS));
        } finally {
            reader.setOnImageAvailableListener(null, null);
        }
    }

    private static final class Shot {
        final byte[] jpeg;
        final Float distance;
        final boolean moving;

        Shot(byte[] jpeg, TotalCaptureResult result) {
            this.jpeg = jpeg;
            this.distance = result.get(CaptureResult.LENS_FOCUS_DISTANCE);
            this.moving = Integer.valueOf(CaptureResult.LENS_STATE_MOVING).equals(result.get(CaptureResult.LENS_STATE));
        }

        boolean matchesFocus(float requested) {
            return !moving && (distance == null || Math.abs(requested - distance) <= Math.max(0.15f, requested * 0.08f));
        }
    }

    private static final class Focus {
        final float value;
        final boolean relative;

        Focus(float value, boolean relative) {
            this.value = value;
            this.relative = relative;
        }

        static Focus parse(String input) {
            if ("-1".equals(input)) {
                return new Focus(Float.NaN, false);
            }
            String prefix = "distance:";
            boolean relative = !input.startsWith(prefix);
            float value = relative ? Integer.parseInt(input) : Float.parseFloat(input.substring(prefix.length()));
            if (!Float.isFinite(value) || value < 0 || (relative && value > 100)) {
                throw new IllegalArgumentException("Invalid focus");
            }
            return new Focus(value, relative);
        }

        float distance(float minimum) {
            return relative ? minimum * value / 100f : Math.min(minimum, value);
        }
    }

    private static boolean hasMode(int[] modes, int mode) {
        return modes != null && Arrays.stream(modes).anyMatch(value -> value == mode);
    }

    private static final class StillSize {
        final Size size;
        final boolean maximum;

        StillSize(Size size, boolean maximum) {
            this.size = size;
            this.maximum = maximum;
        }

        long pixels() {
            return (long) size.getWidth() * size.getHeight();
        }
    }
}
