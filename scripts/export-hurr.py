"""Export Zarxrax's original HurrDeBlur SuperUltraCompact to a local ONNX graph."""
import argparse
import hashlib
from pathlib import Path

import numpy as np
import onnx
from onnx import TensorProto, helper, numpy_helper
import torch


def export(checkpoint, destination):
    expected = "d91fa17c4392918af37e3b9b3a4ebbf2affe591f39046a34f0c67543a35f401e"
    if hashlib.sha256(checkpoint.read_bytes()).hexdigest() != expected:
        raise ValueError("Unexpected HurrDeBlur weights")
    state = torch.load(checkpoint, map_location="cpu", weights_only=True)["params_ema"]
    layers, constants = [], []
    previous = "image"
    for index in range(0, 19):
        key = f"body.{index}"
        output = f"layer_{index}"
        weight = state[key + ".weight"].numpy()
        if index % 2 == 0:
            bias = state[key + ".bias"].numpy()
            constants.append(numpy_helper.from_array(weight, key + ".weight"))
            constants.append(numpy_helper.from_array(bias, key + ".bias"))
            layers.append(helper.make_node("Conv", [previous, key + ".weight", key + ".bias"],
                                           [output], pads=[1, 1, 1, 1]))
        else:
            constants.append(numpy_helper.from_array(weight.reshape(24, 1, 1), key + ".weight"))
            layers.append(helper.make_node("PRelu", [previous, key + ".weight"], [output]))
        previous = output
    layers.append(helper.make_node("Add", ["image", previous], ["restored"]))
    shape = [1, 3, "height", "width"]
    graph = helper.make_graph(
        layers, "HurrDeBlur-SuperUltraCompact", [helper.make_tensor_value_info("image", TensorProto.FLOAT, shape)],
        [helper.make_tensor_value_info("restored", TensorProto.FLOAT, shape)], constants,
    )
    model = helper.make_model(graph, opset_imports=[helper.make_opsetid("", 17)], ir_version=9)
    onnx.checker.check_model(model)
    onnx.save(model, destination)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("checkpoint", type=Path)
    parser.add_argument("destination", type=Path)
    args = parser.parse_args()
    export(args.checkpoint, args.destination)
