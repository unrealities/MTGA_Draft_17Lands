import pickle,sys,numpy as np,json,re
from collections import Counter
sys.path[:0]=["/tmp/claude-1000/s/254298069110/scratchpad/whb/experiments/2026-12-17-measurement"]
from meas_data import newton,expit
def dm(v,least=100):
    c=Counter(v); v=[x if c[x]>=least else "r" for x in v]; return [np.array([y==x for y in v],float) for x,_ in Counter(v).most_common()[1:]]
for s in sys.argv[1:]:
    D=[d for d in pickle.load(open(f"pilot-{s}.pkl","rb")) if (d["w"]>=7 or d["l"]>=3) and len(d["picks"])>=30]
    # per pick: propensity of taking gihwr's card among the two
    R=[(i,p) for i,d in enumerate(D) for p in d["picks"] if p[2] in(1,2)]
    who=np.array([i for i,_ in R]); t=np.array([p[2]==2 for _,p in R],float)
    al=np.array([p[5] for _,p in R]); g=np.array([p[6] for _,p in R]); pk=np.array([(p[0]-1)*14+p[1] for _,p in R],float)
    f=[np.ones(len(t)),al,np.abs(al),np.clip(al,-2,2),g,np.log(.1+g),pk/42,(pk/42)**2,al*pk/42,g*pk/42]
    X=np.column_stack(f); b,_=newton(X,t,np.ones(len(t)),ridge=np.full(X.shape[1],1.0)); e=expit(X@b)
    n=len(D); add=lambda v: np.bincount(who,v,n)
    w=np.array([d["w"] for d in D],float); gm=w+np.array([d["l"] for d in D])
    rest=[[p for p in d["picks"] if p[2]>=4] for d in D]
    q=[np.array([np.mean([h(p) for p in r]) if r else 0 for r in rest]) for h in (lambda p:p[2]==4,lambda p:p[3],lambda p:p[4],lambda p:p[7])]
    q=[(x-x.mean())/x.std() for x in q]
    pl=[c for k in("skill","games","rank") for c in dm([d[k] for d in D])]
    one=[np.ones(n)]; T,B=add(t),add(1-t); res=add(t-e)
    from numpy import float64
    sk=np.array([float(d["skill"] or .55) for d in D])
    print(s,n,"drafts; swaps a draft",len(t)/n,"took gihwr",t.mean(),"win",w.sum()/gm.sum())
    def go(name,treat,ctl,contrast):
        X=np.column_stack(treat+one+ctl); b,V=newton(X,w,gm,ridge=np.full(X.shape[1],1e-3)); c=np.zeros(len(b)); c[:len(contrast)]=contrast; k=100*.25
        r=(w-gm*expit(X@b))[:,None]*X; V=V@(r.T@r)@V
        print(f"  {name}: {k*c@b:+.3f} ({k*(c@V@c)**.5:.3f}) points a swap")
    go("raw contrast",[T,B],[],[1,-1]); go("+player",[T,B],pl,[1,-1]); go("+player+other picks",[T,B],pl+q,[1,-1])
    go("residual",[res],[],[1]); go("residual+player",[res],pl,[1]); go("residual+player+other picks",[res],pl+q,[1])
    X=np.column_stack([res]+one); bb=np.linalg.lstsq(X,sk*100,rcond=None)[0]; print("  placebo: history win rate a swap",bb[0].round(3))
    X=np.column_stack([T,B]+one); bb=np.linalg.lstsq(X,sk*100,rcond=None)[0]; print("  placebo contrast",(bb[0]-bb[1]).round(3))
