import tomllib,sys
d=tomllib.load(open(__file__.replace('check_contrast.py','tokens.toml'),'rb'))
def lum(h):
    h=h.lstrip('#');c=[int(h[i:i+2],16)/255 for i in(0,2,4)]
    c=[x/12.92 if x<=.03928 else((x+.055)/1.055)**2.4 for x in c]
    return .2126*c[0]+.7152*c[1]+.0722*c[2]
def cr(a,b):
    x,y=sorted([lum(a),lum(b)],reverse=True);return (x+.05)/(y+.05)
bad=0
for th in('dark','light'):
    c=d['color'][th]
    for k,lim in(('text',4.5),('ui',3.0)):
        for a,b in d['contrast'][k]:
            r=cr(c[a],c[b])
            if r<lim: bad+=1;print(f'FAIL {th} {a}/{b} {r:.2f}<{lim}')
print('fails',bad);sys.exit(bad>0)
