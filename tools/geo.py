# assets/geo.bin: countries, land as dots, and which country an address belongs to.
import json,csv,struct,sys
src,out=sys.argv[1],sys.argv[2]
C={}
for f in json.load(open(src+'/ne_110m_admin_0_countries.geojson',encoding='utf8'))['features']:
    p=f['properties']; code=p['ISO_A2_EH']
    if len(code)==2 and code.isalpha(): C[code]=(p['NAME_EN'] or p['NAME'],p['LABEL_X'],p['LABEL_Y'])
for c,n,x,y in [('SG','Singapore',103.8,1.35),('HK','Hong Kong',114.2,22.3),('MO','Macao',113.5,22.2),('MT','Malta',14.4,35.9),('BH','Bahrain',50.5,26),('MU','Mauritius',57.5,-20.3),('SC','Seychelles',55.5,-4.7),('MV','Maldives',73.5,4.2),('LI','Liechtenstein',9.5,47.1),('MC','Monaco',7.4,43.7),('AD','Andorra',1.5,42.5),('SM','San Marino',12.4,43.9),('VA','Vatican City',12.4,41.9),('GI','Gibraltar',-5.3,36.1),('IM','Isle of Man',-4.5,54.2),('JE','Jersey',-2.1,49.2),('GG','Guernsey',-2.6,49.5),('FO','Faroe Islands',-6.9,62),('BB','Barbados',-59.5,13.2),('CW','Curacao',-69,12.2),('AW','Aruba',-70,12.5),('KY','Cayman Islands',-81.2,19.3),('BM','Bermuda',-64.8,32.3),('VG','British Virgin Islands',-64.6,18.4),('GU','Guam',144.8,13.4),('CV','Cape Verde',-23.6,15.1),('RE','Reunion',55.5,-21.1),('PF','French Polynesia',-149.4,-17.7),('WS','Samoa',-172.1,-13.8),('TO','Tonga',-175.2,-21.2)]: C.setdefault(c,(n,x,y))
codes=sorted(C); idx={c:i+1 for i,c in enumerate(codes)}
b=bytearray([len(codes)])
for c in codes:
    n,x,y=C[c]; n=n.replace("People's Republic of ","").replace("United States of America","United States").encode(); b+=c.encode()+struct.pack('<hhB',round(x*100),round(y*100),len(n))+n
# Land, from 80 north to 56 south, a dot each 2.5 degrees.
polys=[]
for f in json.load(open(src+'/ne_110m_land.geojson'))['features']:
    g=f['geometry']; polys+= [g['coordinates']] if g['type']=='Polygon' else g['coordinates']
def inside(x,y):
    for p in polys:
        k=False
        for ring in p:
            for (a,b_),(c,d) in zip(ring,ring[1:]):
                if (b_>y)!=(d>y) and x<(c-a)*(y-b_)/(d-b_)+a: k=not k
        if k: return True
    return False
W,H=144,54; bits=bytearray(W*H//8)
for j in range(H):
    row=''
    for i in range(W):
        if inside(-180+2.5*i+1.25,80-2.5*j-1.25): bits[(j*W+i)//8]|=1<<((j*W+i)%8); row+='#'
        else: row+=' '
    if j%3==0: print(row)
b+=bytes([W,H])+bits
def ranges(f,shift):
    # Where one range lies in another, the smaller one knows better.
    src=[(int(a)>>shift,int(z)>>shift,idx.get(c,0)) for a,z,c in csv.reader(open(f))]
    src.sort(key=lambda r:(r[0],-r[1]))
    r=[(0,0)]; stack=[]
    def put(s,c):
        if r[-1][0]==s: r[-1]=(s,c)
        elif r[-1][1]!=c: r.append((s,c))
        if len(r)>1 and r[-1][1]==r[-2][1]: r.pop()
    def close(to):
        while stack and stack[-1][0]<to:
            e,_=stack.pop()
            while stack and stack[-1][0]<=e: stack.pop()
            put(e+1,stack[-1][1] if stack else 0)
    for a,z,c in src:
        close(a); put(a,c); stack.append((z,c))
    close(1<<200); return r
for f,shift,n in [('/geo-whois-asn-country-ipv4-num.csv',0,4),('/geo-whois-asn-country-ipv6-num.csv',64,8)]:
    r=[x for x in ranges(src+f,shift) if x[0]<1<<8*n]; assert all(p[0]<q[0] for p,q in zip(r,r[1:])); print(n,len(r))
    b+=struct.pack('<I',len(r))+b''.join(s.to_bytes(n,'little') for s,_ in r)+bytes(c for _,c in r)
open(out,'wb').write(b); print(len(codes),'countries',len(b),'bytes')
