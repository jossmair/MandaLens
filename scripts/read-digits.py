"""Isolated digit recognition with fixed boxes and a disjoint reference gallery."""
import gzip
from pathlib import Path
import cv2
import numpy as np
from sklearn.neighbors import KNeighborsClassifier
root=Path("target/qa")
digits=np.frombuffer((root/"mnist.idx").read_bytes(),np.uint8,offset=16).reshape(-1,784)
labels=np.frombuffer(gzip.decompress((root/"t10k-labels.gz").read_bytes()),np.uint8,offset=8)
model=KNeighborsClassifier(n_neighbors=3,algorithm="brute").fit(digits[300:].astype(np.float32)/255,labels[300:])
for kind in ("reference","brut","papier","fusion","fusion75"):
    crops=[]
    for seed in range(100):
        def page_for(style):
            return cv2.imread(str(root/"copies"/f"{seed:03}-{style}.png"),cv2.IMREAD_GRAYSCALE)
        page=(cv2.addWeighted(page_for("fusion"),.75,page_for("brut"),.25,0) if kind=="fusion75" else page_for(kind))
        for x,y in [(35,14),(35,49),(69,6)]:
            crop=page[y:y+28,x:x+28].astype(np.float32)
            background=np.percentile(crop,90)
            ink=np.percentile(crop,3)
            crops.append(np.clip((background-crop)/max(1,background-ink),0,1).ravel())
    result=model.predict(np.array(crops,np.float32))
    print(kind,np.count_nonzero(result!=labels[:300]),"/ 300",flush=True)

