"""gihwr-only against the advisor without value to the deck, on every draft of a set."""
import sys,gzip,json,os,csv,time,multiprocessing as mp,pickle
S="/tmp/claude-1000/s/254298069110/scratchpad"; s=sys.argv[1]; NP=int(sys.argv[2])
sys.path[:0]=[S+"/comp",S+"/comp/Tools/AdvisorReplay",S+"/comp/Tools/DeckScoreFit"]
import replay
from decks import deck_hash
replay.App  # noqa
def go(part):
    from src.advisor.engine import DraftAdvisor
    DraftAdvisor.DECK_VALUE_WEIGHT=0.0
    apps={1:replay.App(f"{S}/psmoke/prep/{s}/ratings_a.json.gz"),2:replay.App(f"{S}/psmoke/prep/{s}/ratings_b.json.gz")}
    def alsa(c):
        return float(c.get("deck_colors",{}).get("All Decks",{}).get("alsa",0) or 0)
    out=[]
    with gzip.open(f"{S}/psmoke/dump/{s}.csv.gz","rt",newline="") as f:
        r=csv.reader(f); h=next(r); col={n:i for i,n in enumerate(h)}
        pk=[(i,c[10:]) for i,c in enumerate(h) if c.startswith("pack_card_")]; po=[(i,c[5:]) for i,c in enumerate(h) if c.startswith("pool_")]
        cur=None; keep=False; n=0
        for row in r:
            d=row[col["draft_id"]]
            if d!=cur:
                cur=d; keep=deck_hash(d,"pilotpart")%NP==part
                if keep:
                    app=apps[3-(1+deck_hash(d,"p3fold")%2)]; order=[]
                    rec=dict(id=d,skill=row[col["user_game_win_rate_bucket"]],games=row[col["user_n_games_bucket"]],rank=row[col["rank"]],w=int(float(row[col["event_match_wins"]] or 0)),l=int(float(row[col["event_match_losses"]] or 0)),picks=[]); out.append(rec)
            if not keep: continue
            names=[n for i,n in pk if row[i] not in ("","0") for _ in range(int(row[i]))]
            pool=[n for i,n in po if row[i] not in ("","0") for _ in range(int(row[i]))]
            order=replay.in_pick_order(order,pool)
            P,Q=int(row[col["pack_number"]])+1,int(row[col["pick_number"]])+1
            t=app.cards([row[col["pick"]]]); pack=app.cards(names)
            if not t or len({c["name"] for c in pack})<2: continue
            t=t[0]["name"]; pl=app.cards(order)
            sc=app.advise(pack,pl,P,Q)
            if t not in sc: continue
            a=max(sc,key=lambda k:sc[k]); g={c["name"]:app.gihwr(c) for c in pack}; b=max(g,key=lambda k:g[k])
            m=sum(g.values())/len(g)
            al={c["name"]:alsa(c) for c in pack}
            rec["picks"].append((P,Q,(t==a)*1+(t==b)*2 if a!=b else (4 if t==a else 5), round(replay.regret(sc,t),3), round(g[t]-m,3), round(al[b]-al[a],2), round(g[b]-g[a],2), round(al[t]-sum(al.values())/len(al),2)))
    return out
if __name__=="__main__":
    t=time.time()
    with mp.get_context("fork").Pool(NP) as p: o=sum(p.map(go,range(NP)),[])
    pickle.dump(o,open(f"{S}/psmoke/pilot-{s}.pkl","wb")); print(s,len(o),round(time.time()-t))
