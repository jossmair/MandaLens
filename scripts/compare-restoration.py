"""Offline comparison on crops of actual OSR reference pages with known degradations."""
from pathlib import Path
from time import perf_counter
import cv2
import numpy as np
import onnxruntime as ort
from scipy.signal import convolve2d
from skimage.restoration import wiener, richardson_lucy

paths = sorted(Path("target/qa/osr/reference").glob("*.png"))[::10]
rng = np.random.default_rng(150)
kernel = cv2.getGaussianKernel(5, 1.15)
psf = kernel @ kernel.T
models = {}
opts = ort.SessionOptions()
opts.intra_op_num_threads = 2
for name in ("nafnet-sidd", "nafnet-gopro", "fastdvdnet", "fsenet"):
    models[name] = ort.InferenceSession(str(Path("assets/neural") / (name + ".onnx")), opts, providers=["CPUExecutionProvider"])
scores = {}
def measure(name, reference, func):
    start = perf_counter()
    result = np.clip(func(), 0, 1)
    elapsed = perf_counter() - start
    # Boundary pixels depend on the experimental padding convention.
    error = ((result[6:-6,6:-6] - reference[6:-6,6:-6]) ** 2).mean()
    scores.setdefault(name, []).append((error, elapsed))
def infer(name, frames):
    inp = np.concatenate(frames, axis=2).transpose(2,0,1)[None].astype(np.float32)
    model = models[name]
    return model.run(None, {model.get_inputs()[0].name: inp})[0][0].transpose(1,2,0)
for path in paths:
    img = cv2.cvtColor(cv2.imread(str(path)), cv2.COLOR_BGR2RGB)
    h,w = img.shape[:2]
    ref = img[h//2-48:h//2+48, w//2-64:w//2+64].astype(np.float32)/255
    stack = [(ref + rng.normal(0, 0.035, ref.shape)).clip(0,1).astype(np.float32) for _ in range(5)]
    measure("bruit / brut", ref, lambda:stack[2])
    measure("bruit / moyenne 5", ref, lambda:np.mean(stack,axis=0))
    measure("bruit / NAFNet SIDD", ref, lambda:infer("nafnet-sidd",[stack[2]]))
    measure("bruit / FastDVDnet", ref, lambda:infer("fastdvdnet",stack))
    blur = cv2.filter2D(ref,-1,psf)
    blur = (blur + rng.normal(0,0.008,blur.shape)).clip(0,1).astype(np.float32)
    measure("flou / brut",ref,lambda:blur)
    measure("flou / Wiener",ref,lambda:np.stack([wiener(c,psf,.018,clip=False) for c in blur.transpose(2,0,1)],axis=2))
    measure("flou / Richardson-Lucy 4 iterations",ref,lambda:np.stack([richardson_lucy(c,psf,num_iter=4,clip=False) for c in blur.transpose(2,0,1)],axis=2))
    measure("flou / NAFNet GoPro",ref,lambda:infer("nafnet-gopro",[blur]))
    shadow = ref*np.linspace(0.52,1,128,dtype=np.float32)[None,:,None]
    measure("ombre / brut",ref,lambda:shadow)
    measure("ombre / FSENet",ref,lambda:infer("fsenet",[shadow]))
    shift=np.array([[1,0,1.3],[0,1,-.7]],np.float32)
    shifted=cv2.warpAffine(ref,shift,(128,96),borderMode=cv2.BORDER_REFLECT)
    a,b = (cv2.cvtColor(i,cv2.COLOR_RGB2GRAY) for i in [ref,shifted])
    def warp(offset):
        return cv2.warpAffine(shifted,offset,(128,96),flags=cv2.INTER_LINEAR|cv2.WARP_INVERSE_MAP,borderMode=cv2.BORDER_REFLECT)
    def phase():
        (dx,dy),_=cv2.phaseCorrelate(a,b)
        return warp(np.array([[1,0,dx],[0,1,dy]],np.float32))
    def ecc():
        matrix=np.eye(2,3,dtype=np.float32)
        _,matrix=cv2.findTransformECC(a,b,matrix,cv2.MOTION_TRANSLATION,(cv2.TERM_CRITERIA_COUNT|cv2.TERM_CRITERIA_EPS,30,1e-5))
        return warp(matrix)
    def flow():
        f=cv2.calcOpticalFlowFarneback((a*255).astype("uint8"),(b*255).astype("uint8"),None,.5,3,15,3,5,1.2,0)
        y,x=np.mgrid[:96,:128].astype(np.float32)
        return cv2.remap(shifted,x+f[:,:,0],y+f[:,:,1],cv2.INTER_LINEAR,borderMode=cv2.BORDER_REFLECT)
    for name,func in [("brut",lambda:shifted),("phase",phase),("ECC",ecc),("flux",flow)]:
        measure("translation / "+name,ref,func)
print(len(paths),"crops de references distinctes")
for name,rows in scores.items():
    mse,times=np.array(rows).T
    print(f"{name:36s} {-10*np.log10(mse.mean()):.2f} dB {1000*np.median(times):.2f} ms")

