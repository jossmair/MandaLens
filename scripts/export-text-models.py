import argparse
from pathlib import Path
import pickle
import sys
import types

import numpy as np
import onnxruntime as ort
import torch


class TensorUnpickler(pickle.Unpickler):
    """Load the published Paddle NumPy checkpoint without arbitrary Python classes."""
    def find_class(self, module, name):
        if module in {"numpy.core.multiarray", "numpy._core.multiarray"} and name in {"_reconstruct", "scalar"}:
            return getattr(np._core.multiarray, name)
        if module == "numpy" and name in {"ndarray", "dtype"}:
            return getattr(np, name)
        raise pickle.UnpicklingError(f"Unexpected checkpoint global: {module}.{name}")


class RgbOnly(torch.nn.Module):
    def __init__(self, network, mask):
        super().__init__()
        self.network = network
        self.mask = mask

    def forward(self, rgb):
        if self.mask:
            luminance = rgb[:, 0:1] * .299 + rgb[:, 1:2] * .587 + rgb[:, 2:3] * .114
            mask = (luminance <= luminance.mean(dim=(2, 3), keepdim=True)).to(rgb.dtype)
            rgb = torch.cat((rgb, mask), dim=1)
        return self.network(rgb)[:, :3].clamp(0, 1)


def paddle_state(path, template):
    with path.open("rb") as handle:
        saved = TensorUnpickler(handle).load()
    aliases = {"running_mean": "_mean", "running_var": "_variance", "1.weight": "1._weight"}
    values = {}
    for key, value in template.items():
        if key.endswith(".num_batches_tracked"):
            values[key] = value
            continue
        upstream = key
        if key.endswith(".running_mean") or key.endswith(".running_var"):
            stem, suffix = key.rsplit(".", 1)
            upstream = f"{stem}.{aliases[suffix]}"
        elif key == "block1.1.weight":
            upstream = "block1." + aliases["1.weight"]
        array = saved["transform." + upstream]
        if tuple(array.shape) != tuple(value.shape):
            raise ValueError(f"Incompatible tensor {upstream}: {array.shape} != {value.shape}")
        values[key] = torch.from_numpy(array.copy())
    return values


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("upstream_tsrn_src", type=Path)
    parser.add_argument("checkpoint", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--gestalt", action="store_true")
    args = parser.parse_args()
    sys.path.insert(0, str(args.upstream_tsrn_src.resolve()))
    # The training recognizer package imports unrelated OCR dependencies at startup.
    recognizers = types.ModuleType("model.recognizer")
    recognizers.__path__ = [str(args.upstream_tsrn_src.resolve() / "model" / "recognizer")]
    sys.modules["model.recognizer"] = recognizers
    from model.tsrn import TSRN

    torch.set_num_threads(3)
    mask = not args.gestalt
    network = TSRN(mask=mask, STN=False).eval()
    if args.gestalt:
        state = paddle_state(args.checkpoint, network.state_dict())
    else:
        checkpoint = torch.load(args.checkpoint, map_location="cpu", weights_only=True)["state_dict_G"]
        state = {name: value for name, value in checkpoint.items() if name in network.state_dict()}
    network.load_state_dict(state, strict=True)
    graph = RgbOnly(network, mask).eval()
    torch.manual_seed(8)
    sample = torch.rand((1, 3, 16, 64))
    with torch.no_grad():
        reference = graph(sample).numpy()
        torch.onnx.export(graph, (sample,), args.output, input_names=["rgb"], output_names=["restored"], opset_version=18, dynamo=False)
    session = ort.InferenceSession(str(args.output), providers=["CPUExecutionProvider"])
    actual = session.run(None, {"rgb": sample.numpy()})[0]
    np.testing.assert_allclose(actual, reference, atol=0.0005, rtol=0.0005)
    print(args.output, actual.shape, "max error", np.max(np.abs(actual-reference)), flush=True)


if __name__ == "__main__":
    main()
