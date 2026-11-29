from pathlib import Path
from datetime import datetime
from bisect import bisect_left
import sys, re, math, statistics
p=Path(sys.argv[1])
first=float(sys.argv[2]) if len(sys.argv)>2 else 32
last=float(sys.argv[3]) if len(sys.argv)>3 else 2280
file=next((p/'profile/logs').glob('*.log'))
draw=re.compile(r'(\d+) draws/frame, dropped')
present=re.compile(r'present intervals frame=(\d+) status=(\d+) us=\[([\d, ]+)\]')
star=None; host=[]; blocks=[]
with file.open(encoding='utf8',errors='replace') as f:
 for l in f:
  if star is None:
   if "world entry: the world's first frame" not in l: continue
   star=datetime.fromisoformat(l[:26])
  match=draw.search(l)
  m=present.search(l) if not match else None
  if not match and not m:continue
  t=(datetime.fromisoformat(l[:26])-star).total_seconds()
  if match:host.append((t,int(match[1])))
  elif int(m[2])==0:blocks.append((t,[int(x) for x in m[3].split(',') if int(x)>0]))
ht=[h[0] for h in host]; groups={}; worst=[]
for t,vs in blocks:
 if t<first or t>=last: continue
 i=bisect_left(ht,t)
 near=min(host[max(0,i-1):i+1],key=lambda h:abs(h[0]-t),default=None)
 if not near or abs(near[0]-t)>2.5 or near[1]<1500: continue
 if p.name=='soak' and (486<=t<=1192 or 1445<=t<=1499 or 1724<=t<=1797):continue
 groups.setdefault(int(t//300)*5,[]).extend(vs)
 if vs: worst.append((max(vs),round(t,1),near[1]))
def fmt(v):
 y=sorted(v)
 return {'seconds':round(sum(y)/1e6),'frames':len(y),'fps':round(1e6/statistics.mean(y),2),'low':round(1e6/statistics.mean(y[-math.ceil(.01*len(y)):]),2),'p99_ms':round(y[math.ceil(.99*len(y))-1]/1e3,1),'worst_ms':round(y[-1]/1e3,1),'over_250ms':sum(x>250000 for x in y),'over_1s':sum(x>1000000 for x in y)}
for k,v in groups.items():print('bucket',k,fmt(v))
allvals=[x for vs in groups.values() for x in vs]
if allvals:print('3D total',fmt(allvals),'worst samples',sorted(worst,reverse=True)[:4])
