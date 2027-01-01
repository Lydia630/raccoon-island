in vec2 uv;
out vec4 frag;
uniform vec4 box;  // width, height, corner radius, notch edge (+/-1 top/bottom, +/-2 left/right)
uniform vec4 optics; // pointer x/y, glint position, orb separation
uniform vec4 tint;
uniform vec3 accent;
uniform bool newYear;

float capsule(vec2 p, vec2 halfSize, float r) {
    vec2 q = abs(p)-halfSize+r;
    return length(max(q,0.0))+min(max(q.x,q.y),0.0)-r;
}

float surface(vec2 p) {
    vec2 halfSize=box.xy*0.5;
    float d=capsule(p,halfSize,box.z);
    if(box.w!=0.0) {
        vec2 local=abs(box.w)==2.0 ? p.yx : p;
        vec2 size=abs(box.w)==2.0 ? halfSize.yx : halfSize;
        local.y*=sign(box.w);
        if(local.y<0.0) {
            const float shoulder=16.0;
            vec2 q=vec2(abs(local.x)-size.x, local.y+size.y);
            d=q.y<shoulder && q.x>0.0 ? shoulder-length(q-vec2(shoulder)) : q.x;
            if (q.x>shoulder && q.y<shoulder) d=length(q-vec2(shoulder,0.));
            d=max(d,-q.y);
        }
    }
    if(abs(optics.w)>0.001) {
        float w=abs(optics.w);
        float orb=length(p-vec2(sign(optics.w)*(halfSize.x+28.0*w),0.0))-18.0*w;
        float blend=clamp(0.5+0.5*(orb-d)/17.0,0.,1.);
        d=mix(orb,d,blend)-17.0*blend*(1.0-blend);
    }
    return d;
}

void main() {
    vec2 p=(uv-0.5)*(box.xy+vec2(144.,88.));
    float d=surface(p);
    float aa=max(0.32,0.6*fwidth(d));
    vec2 gradient=vec2(dFdx(d),-dFdy(d));
    if (d>=26.) {
        frag=vec4(0.);
        return;
    }
    vec4 shadow=vec4(0.);
    if (d > -aa) {
        float distanceToShadow=max(0.,surface(p-vec2(0.,6.)));
        float opacity=0.33*exp(-distanceToShadow*0.135)*(1.-smoothstep(12.,26.,d));
        shadow=vec4(0.008,0.011,0.04,1.)*opacity;
        if (d>=aa) {
            frag=shadow;
            return;
        }
    }
    // Beyond 60 pixels the bevel displaces the sample by less than
    // 0.00001 pixels. The interior needs only the tint, glow and sweep.
    bool interior=d < -60.;
    vec2 q=2.*p/box.xy;
    vec2 normal;
    float bevel;
    if (!interior) {
        normal=normalize(gradient+vec2(0.00001));
        bevel=exp(min(d,0.)*0.23);
        q=2.*(p-9.*bevel*normal)/box.xy;
    }
    vec2 ray=q-optics.xy;
    float glow=exp(-dot(ray,ray)*1.8);
    vec2 axis=newYear && box.y>box.x ? q.yx : q;
    float offset=axis.x+axis.y*0.32-optics.z;
    float beam=exp(-offset*offset*9.);
    vec3 body=tint.rgb+vec3(0.012,0.021,0.042)*(1.-q.y);
    body+=accent*(glow*0.081+beam*0.06);
    if (newYear) {
        vec2 dusk=axis-vec2(-0.88,0.8);
        vec2 flare=axis-vec2(0.94,-0.72);
        body+=vec3(0.43,0.047,0.058)*exp(-dot(dusk,dusk)*1.28);
        body+=vec3(0.32,0.074,0.019)*exp(-dot(flare,flare)*1.6);
    }
    if (interior) {
        frag=vec4(body*tint.a,tint.a);
        return;
    }
    float mask=1.-smoothstep(-aa,aa,d);
    float light=abs(dot(normal,vec2(-0.6,-0.8)));
    float square=light*light;
    float shine=square*square*light;
    vec3 edgeColor=mix(accent,newYear ? vec3(1.,0.28,0.22) : vec3(0.78,0.57,1.),smoothstep(-1.,1.,axis.x));
    body+=bevel*edgeColor*(0.067+0.12*shine+0.12*glow);
    float rim=1.-smoothstep(0.2,0.5+aa,abs(d+0.55));
    vec3 rimColor=newYear ? vec3(1.,0.78,0.38) : vec3(0.91,0.96,1.);
    body+=rimColor*rim*(0.15+0.29*shine+0.21*glow+0.24*beam);
    if (newYear) body+=accent*rim*(0.23+0.53*beam);
    body+=edgeColor*exp(-abs(d+3.3+normal.y*1.25)*0.8)*(0.034+0.052*beam);
    float alpha=min(1.0,tint.a+0.16*rim);
    frag=mix(shadow,vec4(body*alpha,alpha),mask);
}
