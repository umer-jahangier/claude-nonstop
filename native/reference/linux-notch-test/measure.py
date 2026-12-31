import sys,time,os
def snap(p):
    s=open(f'/proc/{p}/stat').read().rsplit(')',1)[1].split();cpu=(int(s[11])+int(s[12]))/os.sysconf('SC_CLK_TCK')
    v=0
    for t in os.listdir(f'/proc/{p}/task'):
        for l in open(f'/proc/{p}/task/{t}/status'):
            if l.startswith('voluntary'):v+=int(l.split()[1])
    ns=sum(int(open(f'/proc/{p}/task/{t}/schedstat').read().split()[0]) for t in os.listdir(f'/proc/{p}/task'))
    m={l.split(':')[0]:int(l.split()[1]) for l in open(f'/proc/{p}/smaps_rollup') if 'kB' in l}
    return cpu,v,ns,m['Rss'],m['Pss'],m['Private_Clean']+m['Private_Dirty']
T=int(sys.argv[1]);ps=[(a.split('=')[0],int(a.split('=')[1])) for a in sys.argv[2:]]
a={n:snap(p) for n,p in ps};time.sleep(T)
for n,p in ps:
    x,y=a[n],snap(p);print(f'{n:14} cpu {(y[2]-x[2])/1e6:8.2f} ms in {T}s = {(y[2]-x[2])/1e7/T:.4f}%  wakeups {y[1]-x[1]:5}  rss {y[3]/1024:.1f} MB  pss {y[4]/1024:.1f}  private {y[5]/1024:.1f}')
