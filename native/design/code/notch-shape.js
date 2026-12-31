// The notch outline, drawn for a top edge: L long, T thick, e = flare radius at the edge, r = inner corner radius.
// Closed: notchPath(72, 28, 6, 12). Open: notchPath(372, 440, 6, 24).
const notchPath=(L,T,e,r)=>{r=Math.min(r,T-e>0?T-e:0);const f=n=>n.toFixed(2);return'M0 0 A'+f(e)+' '+f(e)+' 0 0 1 '+f(e)+' '+f(e)+' L'+f(e)+' '+f(T-r)+' A'+f(r)+' '+f(r)+' 0 0 0 '+f(e+r)+' '+f(T)+' L'+f(L-e-r)+' '+f(T)+' A'+f(r)+' '+f(r)+' 0 0 0 '+f(L-e)+' '+f(T-r)+' L'+f(L-e)+' '+f(e)+' A'+f(e)+' '+f(e)+' 0 0 1 '+f(L)+' 0'};

// SVG transform that turns that outline for another edge.
const notchTurn=(edge,T)=>({top:'matrix(1 0 0 1 0 0)',bottom:'matrix(1 0 0 -1 0 '+T+')',left:'matrix(0 1 1 0 0 0)',right:'matrix(0 1 -1 0 '+T+' 0)'})[edge];
