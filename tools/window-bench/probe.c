/* probe MODE LABEL -- program args...   One launch, one line of results. Modes: start, scroll, mem.
 * The same for either program: times are from fork; "names" = text on screen (read back pixels). */
#define _GNU_SOURCE
#include <X11/Xlib.h>
#include <X11/Xutil.h>
#include <X11/Xatom.h>
#include <X11/extensions/XTest.h>
#include <X11/extensions/Xdamage.h>
#include <X11/extensions/XRes.h>
#include <dirent.h>
#include <poll.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
static Display *d; static int dmg; static pid_t pid; static Window win; static Damage damage;
static double now(void){struct timespec t;clock_gettime(CLOCK_MONOTONIC,&t);return t.tv_sec*1e3+t.tv_nsec/1e6;}
static int quiet(Display*x,XErrorEvent*e){(void)x;(void)e;return 0;}
static long prop(Window w,const char*name){Atom t;int f;unsigned long n,l;unsigned char*p=0;long v=-1;
  if(XGetWindowProperty(d,w,XInternAtom(d,name,0),0,1,0,AnyPropertyType,&t,&f,&n,&l,&p)==0&&p){if(n)v=*(long*)p;XFree(p);}return v;}
static long owner(Window w){long p=prop(w,"_NET_WM_PID");if(p>0)return p;XResClientIdSpec q={w,XRES_CLIENT_ID_PID_MASK};long n=0;XResClientIdValue*v=0;
  if(XResQueryClientIds(d,1,&q,&n,&v)==Success){for(long i=0;i<n;i++){pid_t x=XResGetClientPid(&v[i]);if(x>0)p=x;}XResClientIdsDestroy(n,v);}return p;}
static int inked(void){XWindowAttributes a;if(!XGetWindowAttributes(d,win,&a)||a.map_state!=IsViewable)return 0;
  int y=130,h=a.height-190,w=a.width-40;if(h<50||w<100)return 0;
  XImage*i=XGetImage(d,win,20,y,w,h,AllPlanes,ZPixmap);if(!i)return 0;long c=0;
  for(int r=0;r<h;r++){unsigned*p=(unsigned*)(i->data+r*i->bytes_per_line);for(int x=1;x<w;x++)c+=((p[x]^p[x-1])&0xffffff)!=0;}
  XDestroyImage(i);return c>1500;}
/* Wait up to ms for damage on win; returns its time or 0. */
static double drew(double ms){double end=now()+ms;for(;;){while(XPending(d)){XEvent e;XNextEvent(d,&e);
    if(e.type==dmg+XDamageNotify&&((XDamageNotifyEvent*)&e)->drawable==win){double t=now();XDamageSubtract(d,damage,None,None);XFlush(d);return t;}}
  double left=end-now();if(left<=0)return 0;struct pollfd p={ConnectionNumber(d),POLLIN,0};poll(&p,1,(int)left+1);}}
static double cpu(void){char p[300];double s=0;snprintf(p,300,"/proc/%d/task",pid);DIR*q=opendir(p);if(!q)return 0;struct dirent*e;
  while((e=readdir(q)))if(e->d_name[0]!='.'){char f[600];snprintf(f,600,"%s/%s/schedstat",p,e->d_name);FILE*g=fopen(f,"r");double v;if(g){if(fscanf(g,"%lf",&v)==1)s+=v/1e6;fclose(g);}}
  closedir(q);return s;}
static double xcpu(void){static int xp;if(!xp){FILE*f=popen("pgrep -xo Xorg","r");if(f){if(fscanf(f,"%d",&xp)!=1)xp=-1;pclose(f);}}
  char p[60];snprintf(p,60,"/proc/%d/stat",xp);FILE*f=fopen(p,"r");if(!f)return 0;unsigned long u=0,s=0;char b[2000];size_t n=fread(b,1,1999,f);b[n]=0;fclose(f);
  char*q=strrchr(b,')');if(q)sscanf(q+2,"%*c %*d %*d %*d %*d %*d %*u %*u %*u %*u %*u %lu %lu",&u,&s);return(u+s)*10.0;}
static int cmp(const void*a,const void*b){double x=*(double*)a,y=*(double*)b;return(x>y)-(x<y);}
static void maximise(void){XEvent e={0};e.xclient.type=ClientMessage;e.xclient.window=win;e.xclient.message_type=XInternAtom(d,"_NET_WM_STATE",0);
  e.xclient.format=32;e.xclient.data.l[0]=1;e.xclient.data.l[1]=XInternAtom(d,"_NET_WM_STATE_MAXIMIZED_HORZ",0);e.xclient.data.l[2]=XInternAtom(d,"_NET_WM_STATE_MAXIMIZED_VERT",0);e.xclient.data.l[3]=2;
  XSendEvent(d,DefaultRootWindow(d),0,SubstructureRedirectMask|SubstructureNotifyMask,&e);XFlush(d);while(drew(1000));}
static void scroll(const char*label,const char*size){int sx,sy,rx,ry;Window c,r;unsigned m;XQueryPointer(d,DefaultRootWindow(d),&r,&c,&rx,&ry,&sx,&sy,&m);
  XWindowAttributes a;XGetWindowAttributes(d,win,&a);int cx,cy;XTranslateCoordinates(d,win,DefaultRootWindow(d),a.width/2,a.height/2,&cx,&cy,&c);
  XTestFakeMotionEvent(d,-1,cx,cy,0);XFlush(d);while(drew(300));
  double lat[60];int n=0;for(int i=0;i<60;i++){double t=now();XTestFakeButtonEvent(d,5,1,0);XTestFakeButtonEvent(d,5,0,0);XFlush(d);
    double w=drew(300);if(w)lat[n++]=w-t;while(drew(37));}
  qsort(lat,n,sizeof*lat,cmp);
  /* burst: 125 steps a second for 2 s */
  double c0=cpu(),x0=xcpu(),t0=now(),last=t0,worst=0;int frames=0;double gap[2000];
  for(int i=0;i<250;i++){double due=t0+i*8;double t;while((t=due-now())>0){double w=drew(t);if(w){if(frames&&frames<2000){gap[frames-1]=w-last;if(w-last>worst)worst=w-last;}last=w;frames++;}}
    XTestFakeButtonEvent(d,5,1,0);XTestFakeButtonEvent(d,5,0,0);XFlush(d);}
  double sent=now();while(drew(150))last=now();double c1=cpu();
  int late=0;for(int i=0;i<frames-1&&i<2000;i++)late+=gap[i]>25;
  printf("scroll %s %s answered=%d/60 lat_med=%.2f lat_p95=%.2f lat_max=%.2f frames=%d late=%d worst=%.1f behind=%.1f cpu_per_step=%.3f x_per_step=%.2f size=%dx%d\n",label,size,n,n?lat[n/2]:-1,n?lat[n*95/100]:-1,n?lat[n-1]:-1,frames,late,worst,last>sent?last-sent:0,(c1-c0)/250,(xcpu()-x0)/250,a.width,a.height);
  XTestFakeMotionEvent(d,-1,rx,ry,0);XFlush(d);}
static void mem(const char*label,const char*size){sleep(5);char p[600],l[300];long pd=0,pc=0,sw=0,sh=0,pss=0,v;snprintf(p,600,"/proc/%d/smaps_rollup",pid);FILE*f=fopen(p,"r");
  while(f&&fgets(l,300,f)){if(sscanf(l,"Private_Dirty: %ld",&v)==1)pd=v;if(sscanf(l,"Private_Clean: %ld",&v)==1)pc=v;if(sscanf(l,"Swap: %ld",&v)==1)sw=v;if(sscanf(l,"Pss_Shmem: %ld",&v)==1)sh=v;if(sscanf(l,"Pss: %ld",&v)==1)pss=v;}
  if(f)fclose(f);
  long mf=0;snprintf(p,600,"/proc/%d/fd",pid);DIR*q=opendir(p);struct dirent*e;while(q&&(e=readdir(q))){char a[900],t[300]={0};snprintf(a,900,"%s/%s",p,e->d_name);if(readlink(a,t,299)>0&&strstr(t,"memfd:")){struct stat s;if(!stat(a,&s))mf+=s.st_blocks/2;}}
  if(q)closedir(q);
  unsigned long xb=0;XResQueryClientPixmapBytes(d,win,&xb);
  printf("mem %s %s private_dirty=%ld private_clean=%ld swap=%ld shmem=%ld memfd=%ld xpixmaps=%lu pss=%ld total=%ld\n",label,size,pd,pc,sw,sh,mf,xb/1024,pss,pd+sw+sh+mf+(long)(xb/1024));}
int main(int argc,char**argv){if(argc<5)return 2;const char*mode=argv[1],*label=argv[2];d=XOpenDisplay(0);if(!d)return 3;XSetErrorHandler(quiet);int er;
  if(!XDamageQueryExtension(d,&dmg,&er))return 4;Window root=DefaultRootWindow(d);XSelectInput(d,root,SubstructureNotifyMask);XSync(d,0);
  double t0=now();pid=fork();if(!pid){close(ConnectionNumber(d));execvp(argv[4],argv+4);_exit(127);}
  Window cand[64];Damage cd[64];int nc=0;double mapped=0,names=0,settled=0,first=0;
  while(now()-t0<15000){struct pollfd p={ConnectionNumber(d),POLLIN,0};if(!XPending(d)){if(!poll(&p,1,20)){if(names&&now()-settled>700)break;continue;}}
    XEvent e;XNextEvent(d,&e);
    if(e.type==CreateNotify&&!e.xcreatewindow.override_redirect&&nc<64){cand[nc]=e.xcreatewindow.window;cd[nc]=XDamageCreate(d,cand[nc],XDamageReportNonEmpty);nc++;XFlush(d);}
    else if(e.type==dmg+XDamageNotify){XDamageNotifyEvent*x=(void*)&e;double t=now();if(!win&&owner(x->drawable)==pid){win=x->drawable;mapped=t-t0;}
      for(int i=0;i<nc;i++)if(cand[i]==x->drawable){XDamageSubtract(d,cd[i],None,None);if(win==cand[i])damage=cd[i];}
      XFlush(d);if(x->drawable==win){settled=t;if(!first)first=t;if(!names&&inked())names=now();}}
    if(names&&now()-settled>700)break;}
  if(!win||!names){int st=0;pid_t r=waitpid(pid,&st,WNOHANG);printf("FAILED %s win=%lx names=%.0f nc=%d exited=%d st=%x\n",label,win,names,nc,(int)r,st);for(int i=0;i<nc;i++)printf(" %lx owner=%ld\n",cand[i],owner(cand[i]));}
  else{char*shot=getenv("SHOT");if(shot){char k[400];snprintf(k,400,"import -window 0x%lx %s",win,shot);if(system(k))puts("no shot");while(drew(300));}
    double c=cpu();printf("start %s first_draw=%.1f names=%.1f settled=%.1f cpu=%.1f\n",label,mapped,names-t0,settled-t0,c);
    if(!strcmp(mode,"scroll")){scroll(label,"normal");maximise();scroll(label,"max");}
    if(!strcmp(mode,"mem")){mem(label,"normal");maximise();mem(label,"max");}}
  fflush(stdout);kill(pid,SIGTERM);for(int i=0;i<100&&waitpid(pid,0,WNOHANG)==0;i++)usleep(20000);kill(pid,SIGKILL);return 0;}
