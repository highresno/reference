"""Pictures, GIFs, video and vector files to test with. Usage: test_media.py <folder> <ffmpeg>"""
import math, os, random, subprocess, sys
from PIL import Image,ImageDraw,ImageFilter
from multiprocessing import Pool
def one(n):
    r=random.Random(n)
    w,h=r.choice([(3840,2160),(2560,1440),(1920,1080),(1200,1600),(2400,3000),(1080,1920),(1500,1500),(800,600)])
    a=tuple(r.randrange(20,235) for _ in range(3));b=tuple(r.randrange(20,235) for _ in range(3))
    s=Image.new('RGB',(2,2));s.putdata([a,b,b,tuple(r.randrange(255) for _ in range(3))])
    i=s.resize((w,h),Image.BICUBIC);d=ImageDraw.Draw(i)
    for _ in range(40):
        x,y,q=r.randrange(w),r.randrange(h),r.randrange(20,w//4)
        c=tuple(r.randrange(255) for _ in range(3))
        getattr(d,r.choice(['ellipse','rectangle']))([x,y,x+q,y+q*r.uniform(.3,1.2)],fill=c)
    noise=Image.effect_noise((w//2,h//2),30).resize((w,h)).convert('RGB');i=Image.blend(i,noise,.12)
    ext=r.choice(['jpg','jpg','jpg','png','webp'])
    if w>2000 and ext=='png':ext='jpg'
    i.save(f'photo {n:03}.{ext}',**({'quality':88} if ext!='png' else {'compress_level':1}))
if __name__=='__main__':
    ffmpeg=os.path.abspath(sys.argv[2]);os.makedirs(sys.argv[1],exist_ok=True);os.chdir(sys.argv[1])
    with Pool() as p:p.map(one,range(300))
    for n in range(12):
        f=[]
        for k in range(20):
            i=Image.new('RGB',(360,270),(40+n*15,60,120));d=ImageDraw.Draw(i);x=150+110*math.cos(k/20*6.283);d.ellipse([x,100,x+60,160],fill=(250,200,40+n*15));f.append(i)
        f[0].save(f'loop {n:02}.gif',save_all=True,append_images=f[1:],duration=50,loop=0)
    for n in range(12):
        p=' '.join(f'{100+90*math.cos(k*math.pi/(n+3))*(1 if k%2 else .5):.1f},{100+90*math.sin(k*math.pi/(n+3))*(1 if k%2 else .5):.1f}' for k in range(2*(n+3)))
        open(f'star {n:02}.svg','w').write(f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 200"><polygon points="{p}" fill="hsl({n*30},70%,60%)" stroke="#222" stroke-width="3"/></svg>')
    for n, size in enumerate(['1920x1080', '1080x1920', '1280x720', '3840x2160']):
        subprocess.run([ffmpeg, '-v', 'error', '-y', '-f', 'lavfi', '-i', f'testsrc2=s={size}:r=30:d=3', '-c:v', 'mpeg4', '-q:v', '4', f'clip {n}.mp4'], check=True)
