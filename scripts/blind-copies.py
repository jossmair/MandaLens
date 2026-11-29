"""Create a local, anonymous A/B comparison of the 100 reproducible notebook cards."""
from pathlib import Path
import base64, json, random
root = Path("target/qa/copies")
rng=random.Random(15042)
pairs=[]
for i in rng.sample(range(100),100):
    order=rng.sample(["papier","fusion"],2)
    images=[base64.b64encode((root/f"{i:03}-{kind}.png").read_bytes()).decode("ascii") for kind in order]
    pairs.append(dict(images=images,key=order.index("fusion"),card=i))
page='''<!doctype html><html lang="fr"><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>MandaLens · Comparaison à l’aveugle</title>
<style>body{margin:5vh auto;padding:24px;max-width:900px;background:#0e1722;color:#e6f0f4;font:16px system-ui}main{display:flex;gap:12px}section{flex:1}img{width:100%;display:block;border-radius:8px}button{padding:12px 16px;border:1px solid #59839d;background:#183145;color:#fff;border-radius:9px;cursor:pointer;margin:10px 5px 8px 0}button:hover{border-color:#47d4ed}h1{font-size:28px}p{line-height:1.45}</style>
<h1>Quelle copie liriez-vous à la classe ?</h1><p id="position"></p><main><section><img id="a" alt="Copie A"><button onclick="vote(0)">Choisir A</button></section><section><img id="b" alt="Copie B"><button onclick="vote(1)">Choisir B</button></section></main><button id="tie" onclick="vote(2)">Aucune préférence</button><p id="result"></p>
<script>const pairs=PAYLOAD;let votes=[];const el=id=>document.getElementById(id);function draw(){let i=votes.length;if(i===pairs.length){document.querySelector('main').hidden=true;document.querySelector('main').style.display='none';el('tie').hidden=true;el('position').textContent='Comparaison terminée';let win=votes.filter((v,i)=>v===pairs[i].key).length;el('result').textContent='Fusion choisie sur '+win+' des 100 copies. Égalités : '+votes.filter(v=>v===2).length+'.';return}el('position').textContent='Copie '+(i+1)+' sur 100';['a','b'].forEach((id,j)=>{el(id).src='data:image/png;base64,'+pairs[i].images[j]})}function vote(v){votes.push(v);draw()}draw();</script></html>'''
Path("dist/comparaison-copies.html").write_text(page.replace("PAYLOAD",json.dumps(pairs,separators=(",",":"))),encoding="utf8")

