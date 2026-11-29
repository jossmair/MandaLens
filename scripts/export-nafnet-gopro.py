import argparse
import logging
from pathlib import Path
import sys
import types

import numpy as np
import onnxruntime as ort
import torch

parser = argparse.ArgumentParser()
parser.add_argument("upstream", type=Path)
parser.add_argument("weights", type=Path)
parser.add_argument("output", type=Path)
args = parser.parse_args()
sys.path.insert(0, str(args.upstream.resolve()))
# arch_util also imports the BasicSR training logger, which inference does not call.
utils = types.ModuleType("basicsr.utils")
utils.get_root_logger = lambda: logging.getLogger("NAFNet export")
sys.modules["basicsr.utils"] = utils
from basicsr.models.archs.NAFNet_arch import NAFNet

torch.set_num_threads(3)
model = NAFNet(width=32, enc_blk_nums=[1, 1, 1, 28], middle_blk_num=1, dec_blk_nums=[1, 1, 1, 1]).eval()
checkpoint = torch.load(args.weights, map_location="cpu", weights_only=True)
model.load_state_dict(checkpoint["params"])
torch.manual_seed(4)
sample = torch.rand((1, 3, 96, 128))
with torch.no_grad():
    reference = model(sample).numpy()
    torch.onnx.export(model, (sample,), args.output, input_names=["rgb"], output_names=["restored"],
        dynamic_axes={"rgb": {2: "height", 3: "width"}, "restored": {2: "height", 3: "width"}},
        opset_version=18, dynamo=False)
session = ort.InferenceSession(str(args.output), providers=["CPUExecutionProvider"])
actual = session.run(None, {"rgb": sample.numpy()})[0]
np.testing.assert_allclose(actual, reference, atol=0.001, rtol=0.001)
print("NAFNet GoPro max error", np.max(np.abs(actual-reference)), flush=True)
