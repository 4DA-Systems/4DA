// The live 4DA sun. WebGL 2, no libraries, no network requests.
(() => {
/* ------------------------------------------------------------------ shaders */
const NR = 14;   // active regions (the last four float: they appear wherever a flare needs one)
const NP = 9;    // prominences
const HEAD = `#version 300 es
precision highp float; precision highp int; precision highp sampler3D;
#define NR ${NR}
#define NP ${NP}
`;
const QUAD = HEAD + `out vec2 uv; void main(){ vec2 p=vec2((gl_VertexID<<1)&2,gl_VertexID&2); uv=p; gl_Position=vec4(p*2.-1.,0,1); }`;

/* Tiling 3D noise, baked on the GPU once at start. */
const BAKE_LIB = `
uniform float uZ; in vec2 uv; out vec4 o;
uvec3 pcg(uvec3 v){ v=v*1664525u+1013904223u; v.x+=v.y*v.z; v.y+=v.z*v.x; v.z+=v.x*v.y; v^=v>>16u; v.x+=v.y*v.z; v.y+=v.z*v.x; v.z+=v.x*v.y; return v; }
vec3 h3(ivec3 i,int per,uint s){ i=((i%per)+per)%per; return vec3(pcg(uvec3(i)+uvec3(s,s*7u,s*13u)))/4294967295.; }
float gn(vec3 p,int per,uint s){ p*=float(per); ivec3 i=ivec3(floor(p)); vec3 f=fract(p),u=f*f*f*(f*(f*6.-15.)+10.); float r=0.;
  for(int k=0;k<8;k++){ ivec3 c=ivec3(k&1,(k>>1)&1,(k>>2)&1); vec3 g=normalize(h3(i+c,per,s)*2.-1.+1e-4),w=mix(1.-u,u,vec3(c)); r+=w.x*w.y*w.z*dot(g,f-vec3(c)); } return r; }
float wo(vec3 p,int per,uint s){ p*=float(per); ivec3 i=ivec3(floor(p)); vec3 f=fract(p); float d=9.;
  for(int z=-1;z<=1;z++)for(int y=-1;y<=1;y++)for(int x=-1;x<=1;x++){ ivec3 c=ivec3(x,y,z); vec3 q=vec3(c)+h3(i+c,per,s)-f; d=min(d,dot(q,q)); } return sqrt(d); }
`;
const BAKE_NOISE = HEAD + BAKE_LIB + `void main(){ vec3 p=vec3(uv,uZ);
  float r=gn(p,4,1u)+.5*gn(p,8,2u)+.25*gn(p,16,3u);
  float g=gn(p,16,4u)+.6*gn(p,32,5u);
  float b=(1.-abs(gn(p,4,6u))*2.2)*.5+(1.-abs(gn(p,8,7u))*2.2)*.3+(1.-abs(gn(p,16,8u))*2.2)*.2;
  o=vec4(r*.62+.5, g*.62+.5, b, wo(p,8,9u)); }`;
const BAKE_CURL = HEAD + BAKE_LIB + `
vec3 pot(vec3 p){ return vec3(gn(p,4,21u)+.45*gn(p,8,24u),gn(p,4,22u)+.45*gn(p,8,25u),gn(p,4,23u)+.45*gn(p,8,26u)); }
void main(){ vec3 p=vec3(uv,uZ); float e=.006;
  vec3 x=pot(p+vec3(e,0,0))-pot(p-vec3(e,0,0)), y=pot(p+vec3(0,e,0))-pot(p-vec3(0,e,0)), z=pot(p+vec3(0,0,e))-pot(p-vec3(0,0,e));
  o=vec4(vec3(y.z-z.y,z.x-x.z,x.y-y.x)/(2.*e)*.16, pot(p).x); }`;

/* Everything that glows goes through one emission curve, so the whole sun shares one temperature scale. */
const COMMON = `
uniform sampler3D uN, uC;
uniform float uT;
vec3 heat(float I){ I=max(I,0.); return vec3(I, .142*pow(I,1.5), .0042*pow(I,2.4)); }
vec3 abc(vec3 p){ p+=.9*sin(p.yzx*.61+1.3); return .5*vec3(sin(p.z)+cos(p.y),sin(p.x)+cos(p.z),sin(p.y)+cos(p.x)); }   // smooth swirl for the long strands
vec3 curl(vec3 p){ return textureLod(uC,p,0.).xyz; }
`;

const SCENE = HEAD + COMMON + `
in vec2 uv; out vec4 o;
uniform vec3 uCam; uniform mat3 uView, uSpin; uniform vec2 uTan; uniform float uFour, uIgnite;
uniform vec4 uR0[NR], uR1[NR], uR2[NR];   // centre+strength, axis+size, flash / wave angle / wave power / seed
uniform sampler2D uSdf;
const mat3 M=mat3(.00,.80,.60,-.80,.36,-.48,-.60,-.48,.64);

const float FOUR=.80;   // size of the 4
float glyph(vec2 p){ return texture(uSdf,p/FOUR*.5+.5).r*FOUR; }

/* Magnetic field along the surface: each region is a pair of opposite poles. */
void field(vec3 q, out vec3 B, out float act, out float flash, out float wave, out float core){
  B=vec3(0); act=0.; flash=0.; wave=0.; core=0.;
  for(int i=0;i<NR;i++){
    float w=uR0[i].w; if(w<.002) continue;
    vec3 c=uR0[i].xyz,a=uR1[i].xyz; float S=uR1[i].w; vec3 d=q-c; float d2=dot(d,d);
    if(d2<1.3){
      vec3 dp=d-a*S*.42, dm=d+a*S*.42; float p2=dot(dp,dp)+.0016, m2=dot(dm,dm)+.0016;
      B+=w*S*(dp/(p2*sqrt(p2))-dm/(m2*sqrt(m2)))*.05;
      float e=exp(-d2/(S*S*1.5)); act+=w*e;
      core+=w*(exp(-p2/(S*S*.035))+exp(-m2/(S*S*.035)));
      float ln=dot(d,a)/S, wd=dot(d,cross(c,a))/S;
      float rib=exp(-pow((abs(ln)-.30-.10*sin(wd*5.+uR2[i].w*9.))*6.5,2.))*exp(-wd*wd*1.6);   // the two bright ribbons of a real flare
      flash+=uR2[i].x*w*(rib*1.5+.42*exp(-d2/(S*S*.55)));
    }
    if(uR2[i].z>.002){ float an=acos(clamp(dot(q,c),-1.,1.)), x=(an-uR2[i].y); wave+=uR2[i].z*(exp(-x*x*260.)+.35*exp(-max(-x,0.)*9.)*step(x,0.)); }
  }
}

/* One state of the plasma: brush strokes pulled along the flow and the field. */
vec2 plasma(vec3 q, vec3 dir, float act){
  q+=curl(q*.42+.11)*.060;
  vec3 k=curl(q*1.6+uT*.0065); q+=k*.021;
  q+=curl(q*4.9-uT*.013)*.0058;
  vec3 m=M*q; float s=0., st=mix(.0042,.0078,clamp(act,0.,1.));
  for(int i=-2;i<=2;i++) s+=texture(uN,(m+(M*dir)*st*float(i))*4.3).g*(i==0?1.3:1.);
  s/=5.3;
  float fine=texture(uN,m*9.3+.37).r, mid=texture(uN,m*1.5+uT*.0055).r, big=texture(uN,q*.38+.6).r, rid=texture(uN,q*1.15+.21).b;
  float str=clamp((s-.5)*5.+.5+(fine-.5)*1.1,0.,1.7);
  return vec2(str*(.22+1.15*smoothstep(.30,.72,mid))*(.62+.76*smoothstep(.3,.7,big)), rid+(fine-.5)*.22);
}

void main(){
  vec2 nd=uv*2.-1.;
  vec3 rd=normalize(uView*vec3(nd*uTan,1.));
  float b=-dot(uCam,rd); vec3 pc=uCam+rd*b; float bl=length(pc), fw=max(fwidth(bl),1e-5);
  float cov=clamp((1.-bl)/fw+.5,0.,1.);
  float jit=fract(52.9829189*fract(dot(gl_FragCoord.xy,vec2(.06711056,.00583715))));
  vec3 col=vec3(0);

  /* ---- surface ---- */
  if(cov>0.){
    float th=b-sqrt(max(1.-bl*bl,0.)); vec3 p=normalize(uCam+rd*th), q=uSpin*p; float mu=max(dot(p,-rd),0.);
    vec3 B; float act,flash,wave,core; field(q,B,act,flash,wave,core);
    vec3 fl=curl(q*.55+3.1); vec3 dir=B*1.6+fl*.8; dir-=q*dot(dir,q); dir/=length(dir)+.12;
    /* two overlapping copies drift with the current and trade places, so the flow never stops or resets */
    float P=12., f1=fract(uT/P), f2=fract(uT/P+.5); vec3 v=fl*.060+dir*.022*min(act,1.);
    vec2 a=plasma(q-v*(f1-.5)+floor(uT/P)*.371,dir,act), c=plasma(q-v*(f2-.5)+floor(uT/P+.5)*.371+.53,dir,act);
    float w=abs(1.-2.*f1); vec2 pl=mix(a,c,w); pl.x=.5+(pl.x-.5)/sqrt(w*w+(1.-w)*(1.-w))*.82; pl.x=max(pl.x,0.);
    float web=pow(clamp(pl.y*1.12,0.,1.3),9.);
    float I=.16+1.35*pl.x*pl.x+.30*pl.x;
    act=min(act,1.5);
    I*=1.+act*.55;
    I+=act*act*(web*8.+pl.x*pl.x*1.9)+act*web*3.+core*(1.6+web*20.+pl.x*pl.x*5.);
    float spark=smoothstep(.60,.80,texture(uN,q*.9+.77).r)*web; I+=spark*9.;
    I+=flash*(5.+10.*pl.x+10.*web);
    I+=wave*(.35+1.7*pl.x);
    float lm=1.-mu; I*=.86+.30*lm+1.1*lm*lm*lm*lm; I+=.34*pow(lm,6.);
    col=heat(I);

    /* ---- the 4: a block of light set into the front of the sun ---- */
    if(uFour>.001&&p.z>-.1){
      float front=smoothstep(.0,.3,p.z)*smoothstep(0.,.35,uFour), sd=glyph(p.xy)+(1.-uFour)*(.10+.16*pl.y);
      float boil=(pl.x-.5)*.0035+(pl.y-.7)*.008, body=smoothstep(.0045,-.0045,sd+boil);
      /* shafts of light that stream up and down past its edges */
      float shaft=0., sn=texture(uN,vec3(p.x*.95+p.y*.05,p.y*.10-uT*.004,.3+uT*.003)).r; for(int i=1;i<7;i++){ float k=(float(i)+jit-.5)*.042; shaft+=(smoothstep(.02,-.03,glyph(p.xy+vec2(0,k)))+smoothstep(.02,-.03,glyph(p.xy-vec2(0,k))))*exp(-k*9.); }
      shaft*=.12+smoothstep(.40,.78,sn);
      vec3 rr=refract(rd,p,.72); float deep=0.;
      for(int i=0;i<6;i++){ float z=(float(i)+jit)*.030; vec3 s=p+rr*z; deep=max(deep,smoothstep(.014,-.004,glyph(s.xy))*exp(-z*7.)); }
      float d=max(sd,0.), halo=exp(-d*34.)*2.2+exp(-d*9.)*1.15*(.35+1.5*pl.x);
      float inside=clamp(-sd*12.,0.,1.);
      col+=heat(deep*2.6*front*(1.-body))*.8+heat((halo+shaft*.62)*front);
      float core4=smoothstep(.35,.68,texture(uN,vec3(p.x*.55-p.y*.22,p.y*.12-uT*.0035,.1+uT*.002)).r);
      vec3 hot=mix(vec3(3.4,1.75,.62),vec3(6.,4.3,2.5),clamp(core4*.85+inside*.25+(pl.x-.5)*.35,0.,1.))*(.9+.2*web)+flash*3.;
      col=mix(col,hot,body*front*.965);
    }
  }

  /* ---- light standing off the 4, visible when the sun is turned ---- */
  if(uFour>.001&&bl<1.16){
    float t0=b-sqrt(1.16*1.16-bl*bl), t1=bl<1.?b-sqrt(1.-bl*bl):b+sqrt(1.16*1.16-bl*bl), g=0., dt=(t1-t0)/8.;
    for(int i=0;i<8;i++){ vec3 s=uCam+rd*(t0+dt*(float(i)+jit)); float r=length(s),h=r-1.; if(s.z>0.) g+=smoothstep(.03,-.05,glyph(s.xy/r))*exp(-h*26.)*smoothstep(.16,.10,h)*dt; }
    col+=heat(min(g,.25)*6.5*uFour)*.55;
  }

  /* ---- corona: a few samples through the thin gas around the edge ---- */
  if(cov<1.){
    float gl=0., fla=0., hc=bl-1.;
    for(int i=0;i<6;i++){
      float x=(float(i)-2.5)/3.; vec3 s=pc+rd*x*(.28+.5*max(hc,0.)); float r=length(s), h=max(r-1.,0.); vec3 n=uSpin*(s/r);
      n+=curl(n*.6+uT*.004)*.05*min(h*4.,1.);
      float near=0.; for(int j=0;j<NR;j++){ float q=dot(n-uR0[j].xyz,n-uR0[j].xyz); near+=uR0[j].w*(1.+uR2[j].x*3.2)*exp(-q*(7./(.35+uR1[j].w))); }
      float ray=texture(uN,n*.62+vec3(0,0,uT*.0022)).b, str=texture(uN,n*1.9-n*(h*.16-uT*.0022)).r, tip=texture(uN,n*3.4-n*(h*.9-uT*.016)).r;
      float R=pow(clamp(ray*1.1,0.,1.4),5.);
      float pl=smoothstep(.36,.70,texture(uN,n*2.7-n*(h*.10-uT*.0016)).g); gl+=(exp(-h*3.6)*.010+exp(-h*8.)*.095)*(.18+1.5*R)*(.25+1.5*str)*(.35+2.2*near)+exp(-h*11.)*near*pl*.34+exp(-h*16.)*.11*(.5+near)*(.4+str);
      fla+=smoothstep(0.,.16,tip-.43-h*(4.6/(1.+1.6*near)))*exp(-h*17.)*(.55+near);
    }
    col+=(heat(gl/6.*7.)*vec3(1.,1.15,1.)+heat(fla/6.*2.6))*(1.-cov);
  }
  o=vec4(col*uIgnite,1.);
}`;

/* Plasma strands. Three families share one renderer: coronal loops, prominences and the jets on the rim. */
const STRAND_V = (kind) => HEAD + COMMON + `
#define KIND ${kind}
layout(location=0) in vec2 aV; layout(location=1) in vec4 aS; layout(location=2) in vec4 aK;
uniform vec3 uCam; uniform mat3 uView, uSpin; uniform vec2 uTan; uniform float uPx, uIgnite;
uniform vec4 uR0[NR], uR1[NR], uR2[NR];
uniform vec4 uP0[NP], uP1[NP], uP2[NP], uP3[NP], uP4[NP];
out vec3 vW; out vec4 vD; out float vX; flat out vec4 vS;
mat3 SI;
#if KIND==0
vec3 pos(float s){
  int k=int(aK.x); vec3 c=uR0[k].xyz,a=uR1[k].xyz,b=cross(c,a); float S=uR1[k].w, grow=uR2[k].w;
  float sep=S*(.22+1.0*aS.x*aS.x), lat=(mix(aS.y,floor(aS.y*6.)/6.+.083,.72)-.5)*S*1.5*(1.-.35*aS.x), rot=(fract(floor(aS.y*6.)*.618)-.5)*.9+(aK.y-.5)*.22; a=a*cos(rot)+b*sin(rot);
  vec3 f1=c+a*sep*.5+b*lat+(aK.yzw-.5)*.045, f2=c-a*sep*.5+b*lat*.7+(aK.zwy-.5)*.045;
  float an=3.14159*s, sn=sin(an); vec3 n=normalize(mix(f1,f2,.5-.5*cos(an)));
  float H=sep*(.34+.34*aS.z)*(1.+grow);
  vec3 p=n*(.998+H*sn)+b*sn*H*((aS.w-.5)*.35+(fract(floor(aS.y*6.)*.414)-.5)*.9);
  return p+abc(p*3.6+uT*.05+aK.y*.4)*.10*sn*H;
}
#elif KIND==1
vec3 pos(float s){
  int k=int(aK.x); vec3 c=uP0[k].xyz,a=uP1[k].xyz,b=cross(c,a); float e=uP4[k].x, R=uP4[k].y, tw=uP4[k].z, sd=uP4[k].w;
  vec2 A=vec2(uP1[k].w,-.015),B=uP2[k].xy,C=uP2[k].zw,D=uP3[k].xy; float i=1.-s;
  vec2 m=i*i*i*A+3.*i*i*s*B+3.*i*s*s*C+s*s*s*D, d=normalize(3.*i*i*(B-A)+6.*i*s*(C-B)+3.*s*s*(D-C)+1e-5);
  float env=mix(.34+1.35*sin(3.14159*s)*(.6+.8*fract(sd*7.)*s),.16+1.35*pow(s,.8),e), bd=floor(aS.y*17.), r=R*env*(.15+.85*sqrt(fract(bd*.618+.2)))+R*env*(aS.x-.5)*mix(.16,.75,aS.w*aS.w), an=6.28318*(fract(bd*.4142)+(aS.y*17.-bd-.5)*mix(.035,.20,aS.w*aS.w)+tw*s)+uT*.10;
  m+=vec2(-d.y,d.x)*r*cos(an);
  vec3 n=normalize(c+a*m.x+b*(r*sin(an)+m.y*(sd-.5)*.7)), p=n*(1.+m.y);
  float am=(.62+e*.70)*smoothstep(0.,.35,s*(1.-s*(1.-e)*.9)*1.6);
  p+=abc(p*4.6+sd*40.+uT*.09)*.050*am;
  p+=abc(p*11.+sd*70.+uT*.15+fract(bd*.7548)*1.3+aS.z*.6)*.022*am;
  p+=curl(p*2.3+uT*.008+fract(bd*.5698)*.2+aS.w*.10)*.0045*(am+.25);
  return p;
}
#else
vec3 pos(float s){
  float tau=2.6+aK.y*4., q=uT/tau+aK.z, cyc=floor(q), life=q-cyc; vec3 n=normalize(aS.xyz+.25*fract(vec3(.754877,.569840,.438579)*cyc+aK.yzw)-.125);
  float near=0.; for(int j=0;j<NR;j++){ vec3 d=n-uR0[j].xyz; near+=uR0[j].w*exp(-dot(d,d)*9.); }
  float H=(.009+.024*aS.w*aS.w+(aK.x>.965?.085:0.)*aK.w)*(1.+1.1*min(near,1.5))*pow(sin(3.14159*life),.7);
  vec3 l=curl(n*1.1+uT*.004); l-=n*dot(l,n);
  return n*(.996+H*s)+l*H*(.55*s+.9*s*s);
}
#endif
void main(){
  SI=transpose(uSpin); float s=aV.x, W, al=1., u=s; vec3 cv;
  #if KIND==0
    int k=int(aK.x); float st=uR0[k].w; al=st; W=.0013+.0016*aK.z;
    if(st<.01){ gl_Position=vec4(2,2,2,1); return; }
    vD=vec4(s,st,uR2[k].x,uR2[k].w);
  #elif KIND==1
    int k=int(aK.x); float br=uP0[k].w; if(br<.004){ gl_Position=vec4(2,2,2,1); return; }
    /* each strand is a parcel of gas sliding along the rope */
    float len=.22+.5*aK.y, c0=fract(aS.z+uT*(.016+.030*aK.z)); u=(c0*(1.+len)-len)+s*len; 
    al=br*smoothstep(0.,.3,s)*smoothstep(1.,.6,s)*smoothstep(-.03,.03,u)*smoothstep(1.02,.90,u); u=clamp(u,0.,1.); al*=.30+2.1*pow(fract(floor(aS.y*17.)*.7236+.1),2.2);
    W=(.0011+.0021*aK.w)*(1.+uP4[k].x*1.5*u);
    vD=vec4(u,uP3[k].z,uP4[k].x,uP3[k].w);
  #else
    W=.0036*(1.-.75*s); vD=vec4(s,aS.w,aK.x,0.);
  #endif
  vec3 P=SI*pos(u), Q=SI*pos(u+(u>.5?-.012:.012)); vec3 T=(Q-P)*(u>.5?-1.:1.);
  #if KIND==2
    float mu=dot(normalize(P),normalize(uCam-P)); al=smoothstep(.34,.08,abs(mu)); if(al<.01||mu<-.3){ gl_Position=vec4(2,2,2,1); return; }
  #endif
  vec3 e=P-uCam, v=transpose(uView)*e, side=normalize(cross(T,e)+1e-7);
  float px=v.z*uPx, w=max(W,px*.85); al*=W/w;
  P+=side*aV.y*w*1.6; v=transpose(uView)*(P-uCam);
  vW=P; vX=aV.y; vS=vec4(aS.w,aK.y,aK.w,al*uIgnite); gl_Position=vec4(v.xy/uTan,0.,v.z);
}`;
const STRAND_F = (kind) => HEAD + COMMON + `
#define KIND ${kind}
in vec3 vW; in vec4 vD; in float vX; flat in vec4 vS; out vec4 o; uniform vec3 uCam;
void main(){
  vec3 d=vW-uCam; float L=length(d); d/=L; float b=-dot(uCam,d), c=b*b-dot(uCam,uCam)+1.;
  float vis=c>0.?1.-smoothstep(-.004,.004,L-(b-sqrt(c))-.002):1.; if(vis<.01) discard;
  float a=exp(-vX*vX*4.2)*vS.w*vis, s=vD.x; vec3 col;
  #if KIND==0
    float fl=texture(uN,vec3(s*.34-uT*.010*(.5+vS.y),vS.x*7.3,vS.z*5.1)).r, tw=.5+.5*sin(uT*(.10+.25*vS.y)+vS.x*40.);
    float beads=smoothstep(.36,.72,fl), foot=exp(-s*9.)+exp(-(1.-s)*9.);
    float I=(.10+.50*beads)*(.22+.95*tw*tw)*(.75+1.3*foot)+vD.z*(.55+.9*beads);
    col=heat(2.3)*I*a*.62*exp(-sin(3.14159*s)*1.5)*1.25; col=mix(col,col.r*vec3(1.,.50,.13),min(vD.z,.7));
  #elif KIND==1
    vec3 q=vec3(s*.55-uT*.011,vS.x*3.7+uT*.0018,vS.y*2.9); float n=texture(uN,q).r, n2=texture(uN,q*3.1+.4).r, e=vD.z;
    float th=mix(.42,.50,e*smoothstep(.15,1.,s)), f=smoothstep(th,th+.20,n*.72+n2*.28);
    float hot=vD.y*exp(-s*mix(2.2,4.2,e))+.10;
    float I=mix(.45,3.6,clamp(hot,0.,1.)); col=heat(I)/I*(.085+.50*hot)*f*a*(1.-.35*e*s);
    col*=mix(vec3(1.),vec3(1.,.42,.35),smoothstep(.08,.8,s)*(.45+.55*e));
  #else
    col=heat(1.9)*a*(1.-s)*(.30+.55*vD.y)*(vD.z>.965?.75:1.);
  #endif
  o=vec4(col,1.);
}`;

const DOWN = HEAD + `in vec2 uv; out vec4 o; uniform sampler2D uA; uniform vec2 uD;
void main(){ vec3 c=texture(uA,uv).rgb*4.; 
  c+=(texture(uA,uv+uD*vec2(1,1)).rgb+texture(uA,uv+uD*vec2(-1,1)).rgb+texture(uA,uv+uD*vec2(1,-1)).rgb+texture(uA,uv-uD).rgb)*2.;
  c+=texture(uA,uv+uD*vec2(2,0)).rgb+texture(uA,uv-uD*vec2(2,0)).rgb+texture(uA,uv+uD*vec2(0,2)).rgb+texture(uA,uv-uD*vec2(0,2)).rgb;
  o=vec4(min(c/16.,vec3(40.)),1.); }`;
const UP = HEAD + `in vec2 uv; out vec4 o; uniform sampler2D uA; uniform vec2 uD; uniform float uK;
void main(){ vec3 c=texture(uA,uv).rgb*4.;
  c+=(texture(uA,uv+uD*vec2(1,0)).rgb+texture(uA,uv-uD*vec2(1,0)).rgb+texture(uA,uv+uD*vec2(0,1)).rgb+texture(uA,uv-uD*vec2(0,1)).rgb)*2.;
  c+=texture(uA,uv+uD).rgb+texture(uA,uv-uD).rgb+texture(uA,uv+uD*vec2(1,-1)).rgb+texture(uA,uv+uD*vec2(-1,1)).rgb;
  o=vec4(c/16.*uK,1.); }`;
const FINAL = HEAD + `in vec2 uv; out vec4 o; uniform sampler2D uA,uB; uniform float uExp,uBloom,uSeed; uniform vec3 uBg;
float h(vec2 p){ vec3 q=fract(vec3(p.xyx)*.1031); q+=dot(q,q.yzx+33.33); return fract((q.x+q.y)*q.z); }
void main(){ vec3 c=texture(uA,uv).rgb*.86+texture(uB,uv).rgb*uBloom; c=max(c-.0022,0.); vec2 m=min(uv,1.-uv); c*=smoothstep(0.,.13,m.x)*smoothstep(0.,.13,m.y);
  c=1.-exp(-c*uExp); c=mix(12.92*c,1.055*pow(c,vec3(1./2.4))-.055,step(.0031308,c));
  float n=h(gl_FragCoord.xy+uSeed)+h(gl_FragCoord.yx+uSeed+71.)-1.;
  c=uBg+c*(1.-uBg); o=vec4(c+n*(1./255.+.012*c*(1.-c))*smoothstep(0.,.02,c.r-uBg.r),1.); }`;

/* ------------------------------------------------------------------ helpers */
const box = document.getElementById('sun'), cv = document.createElement('canvas'), btn = box.querySelector('button'), hint = box.querySelector('p');
cv.tabIndex = 0; cv.setAttribute('role', 'img'); cv.setAttribute('aria-label', 'The 4DA sun, burning. Arrow keys spin it, Enter sets off a flare.');
const {sin, cos, PI, exp, min, max, abs, hypot, floor, random} = Math;
const lerp = (a, b, t) => a + (b - a) * t, clamp = (x, a, b) => min(max(x, a), b);
const ss = (a, b, x) => { x = clamp((x - a) / (b - a), 0, 1); return x * x * (3 - 2 * x); };
const dot = (a, b) => a[0]*b[0] + a[1]*b[1] + a[2]*b[2];
const norm = a => { const l = hypot(...a) || 1; return [a[0]/l, a[1]/l, a[2]/l]; };
const cross = (a, b) => [a[1]*b[2]-a[2]*b[1], a[2]*b[0]-a[0]*b[2], a[0]*b[1]-a[1]*b[0]];
const mul = (m, v) => [m[0]*v[0]+m[3]*v[1]+m[6]*v[2], m[1]*v[0]+m[4]*v[1]+m[7]*v[2], m[2]*v[0]+m[5]*v[1]+m[8]*v[2]]; // column-major
const mulT = (m, v) => [m[0]*v[0]+m[1]*v[1]+m[2]*v[2], m[3]*v[0]+m[4]*v[1]+m[5]*v[2], m[6]*v[0]+m[7]*v[1]+m[8]*v[2]];
function rng(a){ return () => { a = a + 0x6D2B79F5 | 0; let t = Math.imul(a ^ a >>> 15, 1 | a); t = t + Math.imul(t ^ t >>> 7, 61 | t) ^ t; return ((t ^ t >>> 14) >>> 0) / 4294967296; }; }

/* ------------------------------------------------------------------ the sun's weather */
let R = rng(4);
const sim = { t: 40, age: 0, spin: 0, next: 1.6, flash: 0, activity: 1, four: 1, fourTo: 1 };
const regions = [], proms = [];
const spinM = a => [cos(a),0,-sin(a), 0,1,0, sin(a),0,cos(a)];
const ll = (lat, lon) => { const a = lat*PI/180, o = lon*PI/180; return [cos(a)*sin(o), sin(a), cos(a)*cos(o)]; };
const tangent = (c, ang) => { const e = norm(cross([0,1,0], c)), n = cross(c, e); return [0,1,2].map(i => e[i]*cos(ang) + n[i]*sin(ang)); };
function region(lat, lon, size, str, life){ return { c: ll(lat, lon), a: tangent(ll(lat, lon), (R()-.5)*1.4), size, str, w: 0, life, age: 0, since: 99, grow: 0 }; }
function reset(seed){
  R = rng(seed); Object.assign(sim, { t: 40, age: 0, spin: 0, next: 1.6, flash: 0 }); regions.length = proms.length = 0;
  // opening positions follow the bright patches in the original artwork
  [[18,-52,.34,1],[14,42,.26,.9],[-22,-80,.24,1],[-30,62,.24,.9],[26,84,.27,1],[-44,-8,.20,.7],[52,-30,.17,.6],[-12,172,.32,1],[-52,48,.19,.7],[40,140,.26,.9]]
    .forEach(r => { const g = region(...r, 70 + R()*80); g.w = g.str; regions.push(g); });
  while (regions.length < NR) { const g = region(0, 180, .2, 0, 1e9); g.user = true; regions.push(g); }
  for (let i = 0; i < NP; i++) proms.push({ on: false });
  // two prominences are already standing when the curtain goes up
  launch(ll(38, 86), -PI/2 + .35, { H: .27, sep: .40, dur: 24, age: 9, e0: .52, hot: .55 });
  launch(ll(-47, 78), PI/2 - .3, { H: .10, sep: .24, dur: 20, age: 4, e0: .45, hot: .7 });
  launch(ll(56, -72), -PI/2 - .4, { H: .13, sep: .34, dur: 22, age: 5, e0: .5, hot: .6 });
  launch(ll(-20, -88), PI/2 - .3, { H: .13, sep: .30, dur: 30, age: 6, e0: .6, hot: .6 });
}
function launch(c, ang, o){
  const p = proms.find(p => !p.on) || (o.must && proms.reduce((a, b) => a.age/a.dur > b.age/b.dur ? a : b)); if (!p) return;
  Object.assign(p, { on: true, c, a: tangent(c, ang), age: 0, seed: R(), H: .2, sep: .2, dur: 15, e0: .1, hot: 1, rope: .045, twist: .22 + R()*.5, curl: .7 + R()*.6 }, o);
}
function flare(r, power = 1, must = false){
  r.since = 0; r.power = power;
  // filaments leave along the plane of the sky when they can, where they show best
  const v = mul(spinM(sim.spin), norm(cam.pos)), e = norm(cross(v, r.c)), out = norm(cross(r.c, e));
  const ez = norm(cross([0,1,0], r.c)), nz = cross(r.c, ez); let ang = Math.atan2(dot(out, nz), dot(out, ez)) + (R() < .5 ? PI/2 : -PI/2) + (R()-.5)*1.1;
  launch(r.c, ang, { must, H: lerp(.12, .33, R()**1.3)*(.7+.5*power), sep: r.size*(.8 + .9*R()), dur: 13 + 5*R(), rope: .040 + .022*R() });
}
/* The next flare goes to the emptiest stretch of the rim, so activity travels all the way round the sun. */
function float(c, size, must){
  const pool = regions.filter(r => r.user).sort((a, b) => a.w - b.w), r = pool[0]; if (!must && r.w > .06) return null;
  Object.assign(r, region(0, 0, size, 1, 20)); r.user = true; r.w = 0; r.c = c; r.a = tangent(c, R()*6.28); return r;
}
function pickFlare(must = false){
  const M = spinM(sim.spin), v = norm(cam.pos), x = norm(cross([0,1,0], v)), y = cross(v, x), busy = [];
  const seen = c => { const b = mulT(M, c); return [Math.atan2(dot(b, y), dot(b, x)), dot(b, v)]; };
  for (const p of proms) if (p.on && p.age < p.dur*.8) { const [a, z] = seen(p.c); if (abs(z) < .75) busy.push(a); }
  let best = 0, far = -1;
  for (let i = 0; i < 24; i++) { const a = R()*2*PI, d = min(PI, ...busy.map(b => abs(Math.atan2(sin(a-b), cos(a-b))))) + R()*.35; if (d > far) { far = d; best = a; } }
  const z = R() < .22 ? .45 + .35*R() : -.06 + .30*R(), q = Math.sqrt(1 - z*z), c = norm(mul(M, [0,1,2].map(i => v[i]*z + (x[i]*cos(best) + y[i]*sin(best))*q)));
  return regions.find(r => r.w > .4 && r.since > 9 && dot(r.c, c) > .95) || float(c, .15 + .12*R(), must);
}
function step(dt){
  sim.t += dt; sim.age += dt; sim.spin += dt * .021;
  sim.four += (sim.fourTo - sim.four) * (1 - exp(-dt*2.2));
  sim.next -= dt * (.35 + 1.5*sim.activity);
  if (sim.next < 0) { const r = pickFlare(); if (r) flare(r, .55 + .6*R()*(.5+sim.activity)); sim.next = 1.9 + R()*2.8; }
  sim.flash = 0;
  for (const r of regions) {
    r.age += dt; r.since += dt;
    const on = ss(0, 10, r.age + (r.user ? 9.2 : sim.age === r.age ? 10 : 0)) * (1 - ss(r.life - 14, r.life, r.age));
    r.w += (r.str * on * (.72 + .5*sim.activity) - r.w) * (1 - exp(-dt * (r.user ? 5 : 1)));
    if (!r.user && r.age > r.life) Object.assign(r, region((R() < .5 ? -1 : 1)*(10 + 34*R()), R()*360, .17 + .18*R(), .6 + .5*R(), 80 + 90*R()));
    const s = r.since, p = r.power || 0;
    r.fl = p * (1 - exp(-s/.16)) * (exp(-s/1.5) + .16*exp(-s/6)) * (1 + .13*sin(s*11)*exp(-s*.9));
    r.wave = .10 + s*.34; r.wp = p * .8 * exp(-s*.75) * ss(.15, .7, s);
    r.grow = p * .38 * ss(.2, 4, s) * (1 - ss(7, 16, s));
    const v = mulT(spinM(sim.spin), r.c); sim.flash += r.fl * ss(-.15, .35, dot(v, norm(cam.pos)));
  }
  for (const p of proms) if (p.on && (p.age += dt) > p.dur) p.on = false;
  camera(dt);
}
function promUniforms(p){
  const u = p.age / p.dur, e = ss(p.e0, min(p.e0 + .62, 1), u), rise = 1 - exp(-p.age*.55), H = p.H*(.18 + .82*rise)*(1 + .80*ss(p.e0, 1.25, u)), h = p.sep/2;
  const m = (a, b) => [lerp(a[0], b[0], e), lerp(a[1], b[1], e)], k = p.curl*(.5 + .7*u);
  const B = m([-h*(1.02+.25*p.seed), H*(1.05+.5*p.seed)], [-h*.9 + H*.05, H*.85]), C = m([h*(1.3-.3*p.seed), H*(1.55-.5*p.seed)], [H*.55, H*1.75]), D = m([h, -.015], [H*(.35 + .85*k), H*(1.25 - .55*k)]);
  return { e, B, C, D, br: ss(0, .9, p.age) * (1 - ss(.66, 1, u)), hot: p.hot*(.35 + .9*exp(-p.age/3.2)), rope: p.rope*(.7 + .9*e) };
}

/* ------------------------------------------------------------------ camera */
const cam = { yaw: -.07, pitch: .05, vy: 0, vp: 0, zoom: 1, zoomTo: 1, idle: 99, drag: false, pos: [0,0,5], view: new Float32Array(9), tan: [.27,.27] };
let W = 1, H = 1;
function camera(dt){
  if (!cam.drag) {
    cam.yaw += cam.vy*dt; cam.pitch += cam.vp*dt; const k = exp(-dt*.85); cam.vy *= k; cam.vp *= k; cam.idle += dt;
    const home = ss(4, 9, cam.idle) * (1 - exp(-dt*.55)), t = sim.age;
    cam.yaw = Math.atan2(sin(cam.yaw), cos(cam.yaw));
    cam.yaw += (.09*sin(t*.16 - .8) - cam.yaw)*home; cam.pitch += (.05 + .035*sin(t*.11) - cam.pitch)*home;
  }
  cam.pitch = clamp(cam.pitch, -1.35, 1.35);
  cam.zoom += (cam.zoomTo - cam.zoom)*(1 - exp(-dt*7));
  const as = W/H, T = .27, breathe = cam.fixed ? 1 : 1 + .022*sin(sim.age*.19), d = max(1.45, 1/(.68*T*min(1, as*.98))*breathe/cam.zoom);
  const cp = cos(cam.pitch); cam.pos = [d*cp*sin(cam.yaw), d*sin(cam.pitch), d*cp*cos(cam.yaw)];
  const f = norm(cam.pos.map(x => -x)), r = norm(cross(f, [0,1,0])), u = cross(r, f); cam.view.set([...r, ...u, ...f]); cam.tan = [T*as, T]; cam.d = d;
}

/* ------------------------------------------------------------------ renderer */
let gl, P = {}, tex = {}, strands = [], targets = null, scale = 1, lost = false;
const phone = matchMedia('(pointer: coarse)').matches; const density = () => clamp((phone ? .72 : 1) * (scale + .18), .35, 1);
const vao = {};
function program(v, f){
  const p = gl.createProgram();
  for (const [ty, src] of [[gl.VERTEX_SHADER, v], [gl.FRAGMENT_SHADER, f]]) { const s = gl.createShader(ty); gl.shaderSource(s, src); gl.compileShader(s); gl.attachShader(p, s); p['s'+ty] = s; }
  gl.linkProgram(p); p.u = {}; return p;
}
function check(p){
  if (!gl.getProgramParameter(p, gl.LINK_STATUS)) throw new Error([gl.VERTEX_SHADER, gl.FRAGMENT_SHADER].map(t => gl.getShaderInfoLog(p['s'+t])).join('\n') + gl.getProgramInfoLog(p));
  const n = gl.getProgramParameter(p, gl.ACTIVE_UNIFORMS); for (let i = 0; i < n; i++) { const a = gl.getActiveUniform(p, i), k = a.name.replace('[0]', ''); p.u[k] = gl.getUniformLocation(p, a.name); }
}
function glyphSdf(){
  const A = [[.079,.723],[.364,.723],[.364,-.174],[.542,-.174],[.542,-.411],[.364,-.411],[.364,-.739],[.091,-.739],[.091,-.411],[-.549,-.411],[-.549,-.186]], B = [[.091,.348],[.091,-.174],[-.261,-.174]];
  const N = 384, d = new Float32Array(N*N);
  for (let y = 0; y < N; y++) for (let x = 0; x < N; x++) {
    const px = (x+.5)/N*2-1, py = (y+.5)/N*2-1; let m = 9, ins = false;
    for (const poly of [A, B]) for (let i = 0, j = poly.length-1; i < poly.length; j = i++) {
      const [ax, ay] = poly[i], [bx, by] = poly[j], ex = bx-ax, ey = by-ay, wx = px-ax, wy = py-ay, h = clamp((wx*ex+wy*ey)/(ex*ex+ey*ey), 0, 1);
      m = min(m, hypot(wx-ex*h, wy-ey*h)); if ((ay > py) !== (by > py) && px < ex*(py-ay)/ey + ax) ins = !ins;
    }
    d[y*N+x] = ins ? -m : m;
  }
  const t = gl.createTexture(); gl.bindTexture(gl.TEXTURE_2D, t); gl.texImage2D(gl.TEXTURE_2D, 0, gl.R16F, N, N, 0, gl.RED, gl.FLOAT, d);
  for (const [k, v] of [[gl.TEXTURE_MIN_FILTER, gl.LINEAR],[gl.TEXTURE_MAG_FILTER, gl.LINEAR],[gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE],[gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE]]) gl.texParameteri(gl.TEXTURE_2D, k, v);
  return t;
}
function bake3D(p, N, fmt, mips){
  check(p); const t = gl.createTexture(); gl.bindTexture(gl.TEXTURE_3D, t); gl.texStorage3D(gl.TEXTURE_3D, mips ? Math.log2(N)+1 : 1, fmt, N, N, N);
  gl.texParameteri(gl.TEXTURE_3D, gl.TEXTURE_MIN_FILTER, mips ? gl.LINEAR_MIPMAP_LINEAR : gl.LINEAR); gl.texParameteri(gl.TEXTURE_3D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
  for (const k of [gl.TEXTURE_WRAP_S, gl.TEXTURE_WRAP_T, gl.TEXTURE_WRAP_R]) gl.texParameteri(gl.TEXTURE_3D, k, gl.REPEAT);
  const fb = gl.createFramebuffer(); gl.bindFramebuffer(gl.FRAMEBUFFER, fb); gl.viewport(0, 0, N, N); gl.useProgram(p); gl.bindVertexArray(vao.none);
  for (let z = 0; z < N; z++) { gl.framebufferTextureLayer(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, t, 0, z); gl.uniform1f(p.u.uZ, (z+.5)/N); gl.drawArrays(gl.TRIANGLES, 0, 3); }
  gl.deleteFramebuffer(fb); if (mips) gl.generateMipmap(gl.TEXTURE_3D); return t;
}
function strandMesh(segs, count, seedFn){
  const v = []; for (let i = 0; i <= segs; i++) v.push(i/segs, -1, i/segs, 1);
  const d = new Float32Array(count*8); for (let i = 0; i < count; i++) d.set(seedFn(i), i*8);
  const a = gl.createVertexArray(); gl.bindVertexArray(a);
  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer()); gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(v), gl.STATIC_DRAW); gl.enableVertexAttribArray(0); gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer()); gl.bufferData(gl.ARRAY_BUFFER, d, gl.STATIC_DRAW);
  for (const l of [1, 2]) { gl.enableVertexAttribArray(l); gl.vertexAttribPointer(l, 4, gl.FLOAT, false, 32, (l-1)*16); gl.vertexAttribDivisor(l, 1); }
  return { a, n: (segs+1)*2, count };
}
function init(){
  gl = cv.getContext('webgl2', { alpha: false, antialias: false, powerPreference: 'high-performance' }); if (!gl) throw new Error('no webgl2');
  if (!gl.getExtension('EXT_color_buffer_float') && !gl.getExtension('EXT_color_buffer_half_float')) throw new Error('no float targets');
  gl.getExtension('OES_texture_float_linear'); targets = null; vao.none = gl.createVertexArray();
  const bn = program(QUAD, BAKE_NOISE), bc = program(QUAD, BAKE_CURL);
  P = { scene: program(QUAD, SCENE), down: program(QUAD, DOWN), up: program(QUAD, UP), final: program(QUAD, FINAL) };
  for (const k of [0, 1, 2]) P['s'+k] = program(STRAND_V(k), STRAND_F(k));
  tex.n = bake3D(bn, 128, gl.RGBA8, true); tex.c = bake3D(bc, 64, gl.RGBA16F, false); tex.g = glyphSdf();
  Object.values(P).forEach(check);
  const r = rng(77), q = () => r();
  strands = [
    strandMesh(28, NR*420, i => [q(),q(),q(),q(), i%NR, q(),q(),q()]),
    strandMesh(38, NP*900, i => [q(),q(),q(),q(), i%NP, q(),q(),q()]),
    strandMesh(4, 15000, () => { const z = q()*2-1, a = q()*2*PI, s = Math.sqrt(1-z*z); return [s*cos(a), z, s*sin(a), q(), q(),q(),q(),q()]; })
  ];
}
function target(w, h){
  const t = gl.createTexture(); gl.bindTexture(gl.TEXTURE_2D, t); gl.texStorage2D(gl.TEXTURE_2D, 1, gl.RGBA16F, w, h);
  for (const [k, v] of [[gl.TEXTURE_MIN_FILTER, gl.LINEAR],[gl.TEXTURE_MAG_FILTER, gl.LINEAR],[gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE],[gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE]]) gl.texParameteri(gl.TEXTURE_2D, k, v);
  const f = gl.createFramebuffer(); gl.bindFramebuffer(gl.FRAMEBUFFER, f); gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, t, 0); return { t, f, w, h };
}
function layout(){
  const w = max(16, Math.round(W*scale)), h = max(16, Math.round(H*scale));
  if (targets && targets[0].w === w && targets[0].h === h) return;
  targets?.forEach(t => { gl.deleteTexture(t.t); gl.deleteFramebuffer(t.f); });
  targets = [target(w, h)]; let a = w, b = h; for (let i = 0; i < 7 && min(a, b) > 8; i++) { a = max(1, a >> 1); b = max(1, b >> 1); targets.push(target(a, b)); }
}
const U = {}; for (const [k, n] of [['uR0',NR],['uR1',NR],['uR2',NR],['uP0',NP],['uP1',NP],['uP2',NP],['uP3',NP],['uP4',NP]]) U[k] = new Float32Array(n*4);
function bindCommon(p, r2w){
  gl.useProgram(p); const u = p.u;
  gl.activeTexture(gl.TEXTURE0); gl.bindTexture(gl.TEXTURE_3D, tex.n); gl.uniform1i(u.uN, 0);
  gl.activeTexture(gl.TEXTURE1); gl.bindTexture(gl.TEXTURE_3D, tex.c); gl.uniform1i(u.uC, 1);
  gl.activeTexture(gl.TEXTURE2); gl.bindTexture(gl.TEXTURE_2D, tex.g); if (u.uSdf) gl.uniform1i(u.uSdf, 2);
  gl.uniform1f(u.uT, sim.t); gl.uniform3fv(u.uCam, cam.pos); gl.uniformMatrix3fv(u.uView, false, cam.view); gl.uniformMatrix3fv(u.uSpin, false, spinM(sim.spin)); gl.uniform2fv(u.uTan, cam.tan);
  gl.uniform1f(u.uIgnite, .25 + .75*ss(0, 2.2, sim.age)); if (u.uFour) gl.uniform1f(u.uFour, sim.four); if (u.uPx) gl.uniform1f(u.uPx, 2*cam.tan[1]/targets[0].h);
  for (const k in U) if (u[k]) gl.uniform4fv(u[k], r2w && k === 'uR2' ? r2w : U[k]);
}
const R2L = new Float32Array(NR*4);
function draw(){
  layout();
  regions.forEach((r, i) => { U.uR0.set([...r.c, r.w], i*4); U.uR1.set([...r.a, r.size], i*4); U.uR2.set([r.fl||0, r.wave||0, r.wp||0, r.size*3], i*4); R2L.set([r.fl||0, 0, 0, r.grow], i*4); });
  proms.forEach((p, i) => { if (!p.on) { U.uP0.fill(0, i*4, i*4+4); return; } const q = promUniforms(p);
    U.uP0.set([...p.c, q.br], i*4); U.uP1.set([...p.a, -p.sep/2], i*4); U.uP2.set([...q.B, ...q.C], i*4); U.uP3.set([...q.D, q.hot, p.seed], i*4); U.uP4.set([q.e, q.rope, p.twist, p.seed], i*4); });
  const S = targets[0]; gl.disable(gl.BLEND); gl.bindFramebuffer(gl.FRAMEBUFFER, S.f); gl.viewport(0, 0, S.w, S.h);
  bindCommon(P.scene); gl.bindVertexArray(vao.none); gl.drawArrays(gl.TRIANGLES, 0, 3);
  gl.enable(gl.BLEND); gl.blendFunc(gl.ONE, gl.ONE);
  strands.forEach((m, k) => { bindCommon(P['s'+k], R2L); const dn = k === 2 ? 1 : density(); gl.uniform1f(P['s'+k].u.uIgnite, ss(0, 2.2, sim.age)*.75/dn + .25/dn); gl.bindVertexArray(m.a); gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, m.n, floor(m.count*(k === 2 && phone ? .7 : dn))); });
  gl.disable(gl.BLEND); gl.bindVertexArray(vao.none); gl.activeTexture(gl.TEXTURE0);
  gl.useProgram(P.down); gl.uniform1i(P.down.u.uA, 0);
  for (let i = 1; i < targets.length; i++) { const a = targets[i-1], b = targets[i]; gl.bindFramebuffer(gl.FRAMEBUFFER, b.f); gl.viewport(0, 0, b.w, b.h); gl.bindTexture(gl.TEXTURE_2D, a.t); gl.uniform2f(P.down.u.uD, 1/a.w, 1/a.h); gl.drawArrays(gl.TRIANGLES, 0, 3); }
  gl.enable(gl.BLEND); gl.useProgram(P.up); gl.uniform1i(P.up.u.uA, 0); gl.uniform1f(P.up.u.uK, .82);
  for (let i = targets.length-1; i > 1; i--) { const a = targets[i], b = targets[i-1]; gl.blendColor(.5,.5,.5,1); gl.blendFunc(gl.CONSTANT_COLOR, gl.CONSTANT_COLOR); gl.bindFramebuffer(gl.FRAMEBUFFER, b.f); gl.viewport(0, 0, b.w, b.h); gl.bindTexture(gl.TEXTURE_2D, a.t); gl.uniform2f(P.up.u.uD, 1/a.w, 1/a.h); gl.drawArrays(gl.TRIANGLES, 0, 3); }
  gl.disable(gl.BLEND); gl.bindFramebuffer(gl.FRAMEBUFFER, null); gl.viewport(0, 0, W, H); const f = P.final; gl.useProgram(f);
  gl.bindTexture(gl.TEXTURE_2D, S.t); gl.uniform1i(f.u.uA, 0); gl.activeTexture(gl.TEXTURE1); gl.bindTexture(gl.TEXTURE_2D, targets[1].t); gl.uniform1i(f.u.uB, 1);
  gl.uniform1f(f.u.uExp, 1.12/(1 + .13*sim.flash)); gl.uniform1f(f.u.uBloom, .22); gl.uniform3fv(f.u.uBg, BG); gl.uniform1f(f.u.uSeed, floor(sim.t*24) % 997); gl.drawArrays(gl.TRIANGLES, 0, 3);
}

/* ------------------------------------------------------------------ run loop: only while the sun is on screen */
const BG = (getComputedStyle(document.body).backgroundColor.match(/[\d.]+/g) || [0,0,0]).slice(0, 3).map(v => v/255);
const calm = matchMedia('(prefers-reduced-motion: reduce)');
let paused = calm.matches, seen = true, raf = 0, last = 0, avg = 16, settle = 0, before = 0, prev = 1, bar = 24, crawl = 0;
function size(){
  const w = box.clientWidth, h = box.clientHeight, d = min(devicePixelRatio || 1, 2), k = min(1, 1800/(max(w, h)*d));
  const nw = max(2, Math.round(w*d*k)), nh = max(2, Math.round(h*d*k)); if (nw === W && nh === H) return;
  W = cv.width = nw; H = cv.height = nh; camera(0); if (gl && !lost) draw();
}
/* Lower the detail while that makes it smoother. If it doesn't, the frame rate is capped (a phone in Low Power Mode), so give the detail back. */
function adapt(ms){
  if (ms > 250) { if (++crawl > 3) rest(); return; }   // one long frame is a hiccup; four in a row is a computer without a usable GPU
  crawl = 0; avg += (ms - avg)*.08; if (++settle < (avg > 70 ? 12 : 45)) return;
  if (before && avg > before*.93) { scale = prev; bar = avg*1.2; before = 0; settle = 0; return; }
  before = 0;
  if (avg > bar && scale > .42) { before = avg; prev = scale; scale = max(.42, scale*.8); }
  else if (avg > 70) rest();
  settle = 0;
}
/* far too slow to enjoy, and it would drag the page's scrolling down with it: a still frame, and the visitor can press Play */
function rest(){ paused = true; crawl = 0; avg = 16; label(); }
/* A 120 or 240 Hz screen would redraw this slow fire far more often than anyone can see: left alone it runs at 60 to 100 frames a second. In the hand, every frame. */
function frame(now){
  raf = 0; const ms = now - last; if (ms < 9.5 && !cam.drag && abs(cam.vy) < .05) return run(); last = now; if (!lost) { adapt(ms); const dt = min(ms/1000, .05); if (paused) camera(dt); else step(dt); draw(); }
  run();
}
function run(){ if (!raf && seen && !document.hidden && !lost && (!paused || cam.drag || abs(cam.vy) > .01)) raf = requestAnimationFrame(frame); }
function go(){ if (!raf) last = performance.now(); run(); }
function label(){ btn.setAttribute('aria-label', paused ? 'Play the sun' : 'Pause the sun'); btn.dataset.paused = paused; }

/* ------------------------------------------------------------------ hands on: sideways spins, up and down still scrolls the page */
let held = null, moved = 0, lastMove = 0;
function hit(x, y){
  const r = cv.getBoundingClientRect(), nx = ((x-r.left)/r.width*2-1)*cam.tan[0], ny = (1-(y-r.top)/r.height*2)*cam.tan[1];
  const d = norm(mul(cam.view, [nx, ny, 1])), b = -dot(cam.pos, d), c = b*b - dot(cam.pos, cam.pos) + 1; if (c < 0) return null;
  const t = b - Math.sqrt(c); return norm(cam.pos.map((v, i) => v + d[i]*t));
}
function burst(body){
  const c = norm(mul(spinM(sim.spin), body)), near = regions.find(r => r.w > .45 && dot(r.c, c) > .985);
  flare(near || float(c, .22 + .07*R(), true), 1.15, true); if (paused) toggle(); used();
}
function toggle(){ paused = !paused; label(); go(); }
function used(){ hint.classList.add('used'); }
cv.addEventListener('pointerdown', e => { if (e.button || held) return; held = { id: e.pointerId, x: e.clientX, y: e.clientY, mouse: e.pointerType === 'mouse' }; moved = 0; if (held.mouse) cv.setPointerCapture(e.pointerId); cam.drag = true; cam.vy = cam.vp = 0; go(); });
cv.addEventListener('pointermove', e => {
  if (!held || held.id !== e.pointerId) return; const dx = e.clientX-held.x, dy = held.mouse ? e.clientY-held.y : 0; held.x = e.clientX; held.y = e.clientY; moved += abs(dx)+abs(dy); if (moved < 6) return;
  const k = 3.1/min(box.clientWidth, box.clientHeight), dt = max((e.timeStamp-lastMove)/1000, .008); lastMove = e.timeStamp;
  cam.yaw -= dx*k; cam.pitch += dy*k; cam.vy = lerp(cam.vy, clamp(-dx*k/dt, -8, 8), .4); cam.vp = lerp(cam.vp, clamp(dy*k/dt, -3, 3), .4); cam.idle = 0; used();
});
function up(e){
  if (!held || held.id !== e.pointerId) return; held = null; cam.drag = false; if (e.timeStamp - lastMove > 90) cam.vy = cam.vp = 0;
  if (e.type === 'pointerup' && moved < 6) { const h = hit(e.clientX, e.clientY); if (h) burst(h); } go();
}
cv.addEventListener('pointerup', up); cv.addEventListener('pointercancel', up);
cv.addEventListener('keydown', e => {
  if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') { cam.vy += e.key === 'ArrowLeft' ? 1.1 : -1.1; cam.idle = 0; used(); }
  else if (e.key === 'Enter' || e.key === ' ') { flare(pickFlare(true), 1.15, true); if (paused) toggle(); used(); } else return;
  e.preventDefault(); go();
});
btn.addEventListener('click', toggle);

/* ------------------------------------------------------------------ start: the still picture stays until the first real frame is ready */
function start(){
  try {
    reset(4); init(); size(); sim.age = 3; step(.001); draw(); label();
    // the browser can take the GPU away (a driver reset, a phone short of memory): the still picture comes back until it is returned
    cv.addEventListener('webglcontextlost', e => { e.preventDefault(); lost = true; box.classList.remove('live'); });
    cv.addEventListener('webglcontextrestored', () => { try { init(); lost = false; draw(); box.classList.add('live'); go(); } catch (err) { lost = true; fail(err); } });
    new ResizeObserver(size).observe(box);
    new IntersectionObserver(e => { seen = e[e.length-1].isIntersecting; go(); }).observe(box);
    document.addEventListener('visibilitychange', go);
    calm.addEventListener('change', () => { paused = calm.matches; label(); go(); });
    box.prepend(cv); box.classList.add('live'); go();
  } catch (err) { fail(err); }
}
function fail(err){ console.warn('4DA sun: showing the still picture instead.', err.message); }
/* after the page itself has loaded, so the words and the install command never wait for the sun */
const soon = () => (window.requestIdleCallback || (f => setTimeout(f, 60)))(start, { timeout: 800 });
if (document.readyState === 'complete') soon(); else addEventListener('load', soon);
window.sun4da = { sim, cam, regions, proms, get paused(){ return paused; }, get scale(){ return scale; } };
})();
