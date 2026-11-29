"""Export the Apache-2.0 TF-ESPCN x2 checkpoint to MandaLens HWIO tensors."""
import argparse
import hashlib
from pathlib import Path

import cv2
import numpy as np


def convert(source, output):
    expected = "59f77351e1d7c0057bf6fe088b4a8a07e42c468c8c8aebb674a6b4ea1823221d"
    if hashlib.sha256(source.read_bytes()).hexdigest() != expected:
        raise ValueError("Unexpected TF-ESPCN x2 checkpoint")
    network = cv2.dnn.readNetFromTensorflow(str(source))
    with output.open("wb") as handle:
        handle.write(b"MLSR\x03\0\0\0")
        for conv, add, shape in (
            ("conv1", "add", (64, 1, 5, 5)),
            ("conv2", "add_1", (32, 64, 3, 3)),
            ("conv3", "add_2", (4, 32, 3, 3)),
        ):
            weights, = network.getLayer(conv).blobs
            bias, = network.getLayer(add).blobs
            if weights.shape != shape or bias.size != shape[0]:
                raise ValueError("Unexpected convolution shape")
            handle.write(np.ascontiguousarray(weights.transpose(2, 3, 1, 0), dtype="<f4").tobytes())
            handle.write(np.asarray(bias, dtype="<f4").tobytes())


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("checkpoint", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    convert(args.checkpoint, args.output)
