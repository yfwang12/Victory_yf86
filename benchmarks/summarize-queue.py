import sys, re, statistics as st, json
from pathlib import Path
from datetime import datetime
for name in sys.argv[2:]:
 p=Path(sys.argv[1])/name
 if not (p/'profile/logs').exists():continue
 l=next((p/'profile/logs').glob('*.log')).read_text(encoding='utf8',errors='replace').splitlines()
 mr=next((x for x in l if "world entry: the world's first" in x),None)
 if not mr:continue
 world=datetime.fromisoformat(mr[:26]);times=[]
 def t(line):return (datetime.fromisoformat(line[:26])-world).total_seconds()
 r=json.loads((p/'metrics.json').read_text()) if (p/'metrics.json').exists() else {'seconds':155}
 for x in l:
  if not x.startswith('20') or not (37<=t(x)<r['seconds']):continue
  if "the texture queue's lock in the last 5 seconds:" in x:
   m=re.search(r'waited for (\d+) ms .*?held (\d+) ms taking the slots due',x)
   if m:times.append((t(x),int(m[1]),int(m[2])))
 if times:
  print(name,len(times),'wait/5s median/max',st.median(row[1] for row in times),max(row[1] for row in times),'held/5s median/max',st.median(row[2] for row in times),max(row[2] for row in times))
