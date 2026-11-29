import argparse
from pathlib import Path
import sys

import numpy as np
import onnxruntime as ort
import torch

parser = argparse.ArgumentParser(description="Export the original SD7K FSENet checkpoint.")
parser.add_argument("upstream", type=Path)
parser.add_argument("weights", type=Path)
parser.add_argument("out", type=Path)
args = parser.parse_args()
sys.path.insert(0, str(args.upstream.resolve()))
from models import Model

torch.set_num_threads(3)
model = Model().eval()
checkpoint = torch.load(args.weights, map_location="cpu", weights_only=True)
model.load_state_dict({key.removeprefix("module."): value for key, value in checkpoint["state_dict"].items()})
torch.manual_seed(17)
with torch.no_grad():
    sample = torch.rand((1, 3, 128, 160))
    reference = model(sample).numpy()
    torch.onnx.export(
        model, (sample,), args.out, input_names=["rgb"], output_names=["restored"],
        dynamic_axes={"rgb": {2: "height", 3: "width"}, "restored": {2: "height", 3: "width"}},
        opset_version=18, dynamo=False,
    )
    session = ort.InferenceSession(str(args.out), providers=["CPUExecutionProvider"])
    actual = session.run(None, {"rgb": sample.numpy()})[0]
    np.testing.assert_allclose(actual, reference, atol=0.003, rtol=0.001)
    print("FSENet max error", np.max(np.abs(actual-reference)), flush=True)
    shape_check = session.run(None, {"rgb": np.ones((1, 3, 192, 224), dtype=np.float32) * .68})[0]
    assert shape_check.shape == (1, 3, 192, 224) and np.isfinite(shape_check).all()
