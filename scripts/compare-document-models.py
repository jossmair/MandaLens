"""Measure local ONNX inference on reproducible document crops.

Use scripts/prepare-osr.py to prepare the reference set. The synthetic blur,
noise and downsampling are shared between each model and its baseline.
"""
import gzip
from pathlib import Path
from time import perf_counter

import cv2
import numpy as np
import onnxruntime as ort

ROOT = Path("target/qa")
SOURCE = ROOT / "osr" / "reference"
NETWORKS = Path("assets/neural")
OPTIONS = ort.SessionOptions()
OPTIONS.intra_op_num_threads = 2
OPTIONS.inter_op_num_threads = 1


def open_graph(path):
    return ort.InferenceSession(str(path), OPTIONS, providers=["CPUExecutionProvider"])


def run(session, rgb):
    nchw = np.ascontiguousarray(rgb.transpose(2, 0, 1)[None], dtype=np.float32)
    result, = session.run(None, {session.get_inputs()[0].name: nchw})
    return result[0].transpose(1, 2, 0).clip(0, 1)


def report(name, sums):
    values = np.asarray(sums)
    psnr = -10 * np.log10(values[:, :2].mean(axis=0))
    print(f"{name} | {len(values)} | {psnr[0]:.2f} → {psnr[1]:.2f} dB | "
          f"{np.median(values[:, 2]) * 1000:.2f} ms", flush=True)


def evaluate(paths):
    int8 = open_graph(NETWORKS / "doc-unet-bc16.onnx")
    fp32_path = ROOT / "doc-unet-bc16.onnx"
    fp32 = open_graph(fp32_path) if fp32_path.is_file() else None
    span = open_graph(NETWORKS / "span-x2.onnx")
    extras = {}
    for title, filename in (
        ("HurrDeBlur", "hurr.onnx"),
        ("SuperScale SPAN ×1", "span-1x.onnx"),
        ("PULSE Fast ×2", "pulse-fast.onnx"),
        ("Clark Swin2SR ×2", "clark-swin2sr.onnx.gz"),
    ):
        candidate = ROOT / filename
        if candidate.is_file():
            try:
                if candidate.suffix == ".gz":
                    extras[title] = ort.InferenceSession(gzip.decompress(candidate.read_bytes()),
                                                        OPTIONS, providers=["CPUExecutionProvider"])
                else:
                    extras[title] = open_graph(candidate)
            except Exception as error:
                print(f"{title} | ouverture impossible | {str(error)[:280]}", flush=True)
    results = {name: [] for name in ("BC16 INT8", "BC16 INT8 avec garde", "BC16 FP32",
              "SPAN ×2", "SPAN ×2 borné", "Chaîne Hurr + BC16 + SPAN ×1", *extras)}
    rng = np.random.default_rng(150)
    for path in paths:
        rgb = cv2.cvtColor(cv2.imread(str(path)), cv2.COLOR_BGR2RGB)
        h, w = rgb.shape[:2]
        reference = rgb[h // 2 - 48:h // 2 + 48, w // 2 - 64:w // 2 + 64] / np.float32(255)
        soft = cv2.GaussianBlur(reference, (5, 5), 0.65)
        noisy = (soft + rng.normal(0, 0.025, soft.shape)).clip(0, 1).astype(np.float32)
        down = cv2.resize(reference, (64, 48), interpolation=cv2.INTER_AREA)
        cubic = cv2.resize(down, (128, 96), interpolation=cv2.INTER_CUBIC).clip(0, 1)
        safe = np.s_[6:-6, 6:-6]
        for name, session, source, baseline in (
            ("BC16 INT8", int8, noisy, noisy),
            ("BC16 FP32", fp32, noisy, noisy),
            ("SPAN ×2", span, down, cubic),
        ):
            if session is None:
                continue
            start = perf_counter()
            prediction = run(session, source)
            elapsed = perf_counter() - start
            mse_base = np.mean((baseline[safe] - reference[safe]) ** 2)
            results[name].append((mse_base, np.mean((prediction[safe] - reference[safe]) ** 2), elapsed))
            if name == "BC16 INT8":
                guarded = protect_ink(source, prediction)
                results["BC16 INT8 avec garde"].append(
                    (mse_base, np.mean((guarded[safe] - reference[safe])**2), elapsed)
                )
            if name == "SPAN ×2":
                bounded = (baseline + (prediction - baseline).clip(-16 / 255, 16 / 255) * 0.75).clip(0, 1)
                results["SPAN ×2 borné"].append(
                    (mse_base, np.mean((bounded[safe] - reference[safe]) ** 2), elapsed)
                )
        for name, session in tuple(extras.items()):
            try:
                source, baseline = (down, cubic) if name.endswith("×2") else (noisy, noisy)
                start = perf_counter()
                height, width = source.shape[:2]
                _, _, fixed_h, fixed_w = session.get_inputs()[0].shape
                pad_h = max(0, fixed_h - height) if isinstance(fixed_h, int) else 0
                pad_w = max(0, fixed_w - width) if isinstance(fixed_w, int) else 0
                padded = np.pad(source, [(0, pad_h), (0, pad_w), (0, 0)], mode="reflect")
                prediction = run(session, padded)[:reference.shape[0], :reference.shape[1]]
                elapsed = perf_counter() - start
                if prediction.shape != reference.shape:
                    raise ValueError(f"dimensions de sortie {prediction.shape}")
                results[name].append((np.mean((baseline[safe] - reference[safe])**2),
                                      np.mean((prediction[safe] - reference[safe])**2), elapsed))
            except Exception as error:
                print(f"{name} | inférence impossible | {str(error)[:280]}", flush=True)
                del extras[name]
        if "HurrDeBlur" in extras and "SuperScale SPAN ×1" in extras:
            start = perf_counter()
            restored = run(extras["HurrDeBlur"], noisy)
            restored = protect_ink(restored, run(int8, restored))
            restored = run(extras["SuperScale SPAN ×1"], restored)
            results["Chaîne Hurr + BC16 + SPAN ×1"].append((
                np.mean((noisy[safe] - reference[safe])**2),
                np.mean((restored[safe] - reference[safe])**2),
                perf_counter() - start))
    for name, metrics in results.items():
        if metrics:
            report(name, metrics)


def protect_ink(image, cleaned):
    rgb = image * 255
    light = rgb @ np.array([0.212, 0.715, 0.073], dtype=np.float32)
    protect = np.maximum(np.ptp(rgb, axis=2), cv2.dilate(light, cv2.getStructuringElement(cv2.MORPH_CROSS, (3, 3))) - light)
    weight = (0.62 - 0.02 * protect).clip(0.08, 0.62)[..., None]
    return (image + (cleaned - image).clip(-16 / 255, 16 / 255) * weight).clip(0, 1)


def flattener_gate():
    path = ROOT / "flattener-gate.onnx"
    if not path.is_file():
        return
    model = open_graph(path)
    overlaps = []
    times = []
    rng = np.random.default_rng(96)
    for _ in range(30):
        corners = np.array([[16, 14], [124, 20], [129, 171], [18, 178]])
        corners = (corners + rng.integers(-12, 13, size=corners.shape)).astype(np.int32)
        mask = np.zeros((192, 144), np.uint8)
        cv2.fillConvexPoly(mask, corners, 1)
        observed = np.repeat(np.where(mask > 0, 221, 69).astype(np.uint8)[:, :, None], 3, axis=2)
        for row in range(35, 155, 13):
            cv2.line(observed, (29, row), (102, row + 2), (123, 116, 104), 1)
        nchw = np.ascontiguousarray(observed.transpose(2, 0, 1)[None], dtype=np.float32) / 255
        start = perf_counter()
        probability, = model.run(None, {model.get_inputs()[0].name: nchw})
        times.append(perf_counter() - start)
        found = probability.squeeze() > 0.5
        overlaps.append(np.count_nonzero(mask & found) / np.count_nonzero(mask | found))
    print(f"Flattener Gate | 30 feuilles simulées | IoU médiane {np.median(overlaps):.3f} | "
          f"{np.median(times) * 1000:.2f} ms", flush=True)


def uvdoc_demo():
    source = ROOT / "uvdoc-paddle-demo.jpg"
    if not source.is_file():
        return
    model = open_graph(NETWORKS / "uvdoc.onnx")
    image = cv2.imread(str(source))
    factor = min(1.0, 1280 / max(image.shape[:2]))
    image = cv2.resize(image, None, fx=factor, fy=factor, interpolation=cv2.INTER_AREA)
    start = perf_counter()
    corrected = run(model, image / np.float32(255))
    print(f"UVDoc | {image.shape[1]} × {image.shape[0]} | "
          f"{(perf_counter() - start) * 1000:.1f} ms", flush=True)
    normalized = (corrected[:, :, ::-1] * 255).round().astype(np.uint8)
    cv2.imwrite(str(ROOT / "uvdoc-resultat-paddle.jpg"), normalized)


if __name__ == "__main__":
    paths = sorted(SOURCE.glob("*.png"))
    if not paths:
        raise SystemExit("Missing OSR reference images")
    evaluate(paths)
    uvdoc_demo()

    flattener_gate()
