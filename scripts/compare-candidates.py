"""Evaluate candidate checkpoints on held-out OSR reference crops on the local CPU."""
from pathlib import Path
import sys
import time
import cv2
import torch
import numpy as np
import onnxruntime as ort
root=Path("target/qa/candidates")
sys.path[:0]=[str(root.resolve()),str(Path("target/qa/bench-libs").resolve())]
from spandrel import ModelLoader
import restormer_arch
import docres_arch

torch.set_num_threads(2)
paths=sorted(Path("target/qa/osr/reference").glob("*.png"))[::10]
def tensor(image):
    return torch.from_numpy(np.ascontiguousarray(image.transpose(2,0,1))).unsqueeze(0)
def state(path):
    return torch.load(path,weights_only=True,map_location="cpu")
def load(name):
    if name=="HAT":
        opts=ort.SessionOptions()
        opts.intra_op_num_threads=2
        ses=ort.InferenceSession(str(root/"hat_srx2.onnx"),opts,providers=["CPUExecutionProvider"])
        return lambda x:torch.from_numpy(ses.run(None,{ses.get_inputs()[0].name:x.numpy()})[0])
    if name=="DocRes":
        net=docres_arch.Restormer(inp_channels=6,out_channels=3,num_blocks=[2,3,3,4],dual_pixel_task=True)
        net.load_state_dict({k.removeprefix("module."):v for k,v in state(root/"docres.pkl")["model_state"].items()})
        return net.eval()
    if name=="Restormer":
        net=restormer_arch.Restormer()
        net.load_state_dict(state(root/"single_image_defocus_deblurring.pth")["params"])
        return net.eval()
    pattern={"BSRGAN":"BSRGAN*","SwinIR":"002*","SCUNet":"scunet*","DRUNet":"drunet*"}[name]
    return ModelLoader().load_from_state_dict(state(next(root.glob(pattern)))).eval()
for name in (sys.argv[1:] or ["DRUNet","SCUNet","Restormer","DocRes","SwinIR","BSRGAN","HAT"]):
    rng=np.random.default_rng(150)
    try:
        model=load(name)
        rows=[]
        for path in paths:
            img=cv2.cvtColor(cv2.imread(str(path)),cv2.COLOR_BGR2RGB)
            h,w=img.shape[:2]
            ref=img[h//2-48:h//2+48,w//2-64:w//2+64].astype(np.float32)/255
            if name in ("DRUNet","SCUNet"):
                obs=(ref+rng.normal(0,.035,ref.shape)).clip(0,1).astype(np.float32)
                baseline=obs
            elif name=="Restormer":
                obs=(cv2.GaussianBlur(ref,(5,5),1.15)+rng.normal(0,.008,ref.shape)).clip(0,1).astype(np.float32)
                baseline=obs
            elif name=="DocRes":
                real=cv2.cvtColor(cv2.imread(str(Path("target/qa/osr/capture")/path.name)),cv2.COLOR_BGR2RGB)
                baseline=real[h//2-48:h//2+48,w//2-64:w//2+64].astype(np.float32)/255
                bgr=(baseline[:,:,::-1]*255).astype(np.uint8)
                enlarged=cv2.resize(bgr,(1024,1024))
                bg=cv2.medianBlur(cv2.dilate(enlarged,np.ones((7,7),np.uint8)),21)
                obs=np.concatenate([bgr,cv2.resize(bg,(128,96))],axis=2).astype(np.float32)/255
            else:
                obs=cv2.resize(ref,(64,48),interpolation=cv2.INTER_AREA)
                baseline=cv2.resize(obs,(128,96),interpolation=cv2.INTER_CUBIC)
            start=time.perf_counter()
            with torch.inference_mode():
                out=model(tensor(obs)).squeeze(0).permute(1,2,0).numpy().clip(0,1)
            latency=time.perf_counter()-start
            if name=="DocRes":out=out[:,:,::-1]
            crop=np.s_[6:-6,6:-6]
            rows.append([np.mean((v[crop]-ref[crop])**2) for v in [baseline,out]]+[latency])
        metrics=np.array(rows)
        print(name,len(rows),"PSNR (reference de comparaison, candidat)",-10*np.log10(metrics[:,:2].mean(axis=0)),"mediane ms",np.median(metrics[:,2])*1000,flush=True)
    except Exception as exc:
        print(name,type(exc).__name__,str(exc)[:1200],flush=True)

